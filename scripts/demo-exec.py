#!/usr/bin/env python3
"""Drive a `palestre exec` (annex K) from a fake client, in either of its two forms.

Python standard library only (3.11 or later, for `tomllib`). The script starts
your binary itself, talks to it as the reference client would, and shows or
checks what comes back:

    --mode tcp   palestre exec --listen 127.0.0.1:<port>   binary frames (K.2)
    --mode fifo  palestre exec --in <fifo> --out <fifo>    one text line per message (K.2)

Two commands:

    demo PROGRAM.pbc   one execution, every message printed both ways; the fake
                       client answers SENSE, ACT and RAND with fixed values
    check PATH...      replay test cases (a case directory, or any tree holding
                       some) as corpus/FORMAT.md describes, and compare the
                       callbacks and the RESULT with expected.json

Examples:

    python3 scripts/demo-exec.py --mode fifo demo corpus/edge/032-act-already-acted/program.pbc
    python3 scripts/demo-exec.py --mode tcp --palestre target/release/palestre check corpus/
    python3 scripts/demo-exec.py --connect 127.0.0.1:9000 check corpus/edge/016-gas-exact-exhaustion

Exit status: 0 when every case conforms (or the demo ran to its RESULT), 1 otherwise.
"""

import argparse
import json
import os
import select
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # Python < 3.11: `demo` still works, `check` does not.
    tomllib = None

# --- K.3: the thirteen messages -------------------------------------------------

TYPES = {
    "OPEN": 0x11, "READY": 0x12, "SUBMIT": 0x13, "SESSION": 0x14,
    "EXEC": 0x15, "SENSE": 0x16, "SENSED": 0x17, "ACT": 0x18,
    "ACTED": 0x19, "RAND": 0x1A, "DREW": 0x1B, "RESULT": 0x1C,
    "ERROR": 0x1D,
}
NAMES = {byte: name for name, byte in TYPES.items()}

# K.2: the bound on what a server may send.
MAX_LEN_TO_CLIENT = 4_194_304
MAX_LINE_TO_CLIENT = MAX_LEN_TO_CLIENT + 64

REPLY_TO = {"SENSE": "SENSED", "ACT": "ACTED", "RAND": "DREW"}


class Failure(Exception):
    """The server did something the protocol forbids, or nothing at all."""


class Refused(Exception):
    """The server answered ERROR (K.8)."""

    def __init__(self, code, message):
        super().__init__(f"{code} — {message}")
        self.code = code


# --- a byte pipe with a deadline ---------------------------------------------------


class Pipe:
    """A bidirectional byte stream: one socket, or two FIFO descriptors."""

    def __init__(self, read_fd, write_fd, closer, timeout):
        self.read_fd, self.write_fd, self.closer = read_fd, write_fd, closer
        self.timeout = timeout
        self.buffer = b""

    def write(self, data):
        view = memoryview(data)
        while view:
            written = os.write(self.write_fd, view)
            view = view[written:]

    def _fill(self):
        ready, _, _ = select.select([self.read_fd], [], [], self.timeout)
        if not ready:
            raise Failure(f"no answer within {self.timeout} s")
        chunk = os.read(self.read_fd, 65536)
        if not chunk:
            raise Failure("the server closed the connection")
        self.buffer += chunk

    def read_exact(self, n):
        while len(self.buffer) < n:
            self._fill()
        data, self.buffer = self.buffer[:n], self.buffer[n:]
        return data

    def read_line(self, limit):
        while b"\n" not in self.buffer:
            if len(self.buffer) > limit:
                raise Failure(f"a line longer than {limit} bytes (K.2)")
            self._fill()
        line, self.buffer = self.buffer.split(b"\n", 1)
        return line

    def close(self):
        self.closer()


# --- the two encodings (K.2) --------------------------------------------------------


class BinaryCodec:
    """`type` byte, big-endian u32 length, payload."""

    def __init__(self, pipe):
        self.pipe = pipe

    def send(self, name, payload):
        self.pipe.write(struct.pack(">BI", TYPES[name], len(payload)) + payload)

    def recv(self):
        kind, length = struct.unpack(">BI", self.pipe.read_exact(5))
        if kind not in NAMES:
            raise Failure(f"unknown message type 0x{kind:02x} (K.2)")
        if length > MAX_LEN_TO_CLIENT:
            raise Failure(f"a frame of {length} bytes, over the bound of K.2")
        return NAMES[kind], self.pipe.read_exact(length)


class TextCodec:
    """`NAME JSON` per line; SUBMIT carries the .pbc as a JSON string of hex."""

    def __init__(self, pipe):
        self.pipe = pipe

    def send(self, name, payload):
        if name == "SUBMIT":
            payload = json.dumps(payload.hex()).encode()
        self.pipe.write(name.encode() + b" " + payload + b"\n")

    def recv(self):
        line = self.pipe.read_line(MAX_LINE_TO_CLIENT).rstrip(b"\r")
        name, space, payload = line.partition(b" ")
        name = name.decode("ascii", "replace")
        if not space or name not in TYPES:
            raise Failure(f"not a `NAME JSON` line: {line[:80]!r}")
        return name, payload


# --- launching the server, in each of its two forms ----------------------------------


class Server:
    """Your `palestre exec`, started by this script; one `connect()` per K.4 connection."""

    def __init__(self, args):
        self.args = args
        self.mode = args.mode
        self.dir = Path(tempfile.mkdtemp(prefix="palestre-exec-"))
        self.processes = []
        self.address = None
        if args.connect:
            self.mode = "tcp"
            self.address = args.connect
        elif self.mode == "tcp":
            self.address = self._start_tcp()

    def _spawn(self, extra):
        log = open(self.dir / f"exec-{len(self.processes)}.log", "wb")
        command = [self.args.palestre, "exec", *extra]
        try:
            process = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        except OSError as e:
            raise Failure(f"cannot start `{' '.join(command)}`: {e}")
        process.log = Path(log.name)
        self.processes.append(process)
        return process

    def _start_tcp(self):
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        address = f"127.0.0.1:{port}"
        process = self._spawn(["--listen", address])
        deadline = time.monotonic() + self.args.timeout
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise Failure(f"`exec --listen` exited with {process.returncode}{tail(process)}")
            try:
                socket.create_connection(("127.0.0.1", port), timeout=1).close()
                return address
            except OSError:
                time.sleep(0.05)
        raise Failure(f"`exec --listen` accepted nothing within {self.args.timeout} s")

    def connect(self):
        """A fresh connection, wrapped in the codec of the mode."""
        if self.mode == "tcp":
            host, _, port = self.address.rpartition(":")
            sock = socket.create_connection((host, int(port)), timeout=self.args.timeout)
            pipe = Pipe(sock.fileno(), sock.fileno(), sock.close, self.args.timeout)
            return BinaryCodec(pipe)
        return self._connect_fifo()

    def _connect_fifo(self):
        n = len(self.processes)
        fifo_in, fifo_out = self.dir / f"in-{n}.fifo", self.dir / f"out-{n}.fifo"
        os.mkfifo(fifo_in)
        os.mkfifo(fifo_out)
        process = self._spawn(["--in", str(fifo_in), "--out", str(fifo_out)])
        # K.0: the client opens `--in` for writing first, then `--out` for reading.
        write_fd = open_fifo(fifo_in, os.O_WRONLY, process, self.args.timeout,
                             "open `--in` for reading")
        read_fd = open_fifo(fifo_out, os.O_RDONLY, process, self.args.timeout,
                            "open `--out` for writing, after `--in` (K.0)")

        def close():
            os.close(write_fd)  # EOF on `--in`: the server ends its connection (K.0)
            os.close(read_fd)

        pipe = Pipe(read_fd, write_fd, close, self.args.timeout)
        return TextCodec(pipe)

    def stop(self):
        for process in self.processes:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    process.kill()
        shutil.rmtree(self.dir, ignore_errors=True)


def open_fifo(path, flags, process, timeout, what):
    """Open one end of a FIFO without hanging if the server never opens the other."""
    result = {}

    def opener():
        try:
            result["fd"] = os.open(path, flags)
        except OSError as e:
            result["error"] = e

    thread = threading.Thread(target=opener, daemon=True)
    thread.start()
    deadline = time.monotonic() + timeout
    while thread.is_alive() and time.monotonic() < deadline and process.poll() is None:
        thread.join(0.05)
    if thread.is_alive():
        # Unblock the opener by playing the missing end ourselves, then give up.
        other = os.O_RDONLY if flags == os.O_WRONLY else os.O_WRONLY
        try:
            os.close(os.open(path, other | os.O_NONBLOCK))
        except OSError:
            pass
        thread.join(1)
        if "fd" in result:
            os.close(result["fd"])
        if process.poll() is not None:
            raise Failure(f"`exec` exited with {process.returncode}{tail(process)}")
        raise Failure(f"`exec` did not {what} within {timeout} s")
    if "error" in result:
        raise Failure(f"cannot open {path}: {result['error']}")
    return result["fd"]


def tail(process):
    try:
        lines = process.log.read_text(errors="replace").strip().splitlines()
    except OSError:
        return ""
    return (": " + lines[-1]) if lines else ""


# --- the client side of K.4 ----------------------------------------------------------


class Client:
    def __init__(self, codec, show):
        self.codec, self.show = codec, show

    def send(self, name, obj=None, raw=None):
        payload = raw if raw is not None else json.dumps(obj, separators=(",", ":")).encode()
        self.show("C -> S", name, f"<{len(raw)} bytes of .pbc>" if raw is not None else payload)
        self.codec.send(name, payload)

    def recv(self):
        name, payload = self.codec.recv()
        self.show("S -> C", name, payload)
        try:
            obj = json.loads(payload)
        except ValueError as e:
            raise Failure(f"{name} does not carry JSON: {e}")
        if name == "ERROR":
            raise Refused(obj.get("code"), obj.get("message"))
        return name, obj

    def expect(self, wanted):
        name, obj = self.recv()
        if name != wanted:
            raise Failure(f"{name} where {wanted} was expected (K.4)")
        return obj

    def open(self):
        self.send("OPEN", {"proto": 1, "client": "demo-exec.py"})
        return self.expect("READY")

    def submit(self, pbc):
        self.send("SUBMIT", raw=pbc)
        return self.expect("SESSION")["session"]

    def exec(self, session, mem, budget, answer):
        """Run once; `answer(name, request)` gives the reply to each callback."""
        self.send("EXEC", {"session": session, "mem": mem, "budget": budget})
        while True:
            name, obj = self.recv()
            if name == "RESULT":
                return obj
            if name not in REPLY_TO:
                raise Failure(f"{name} during an execution (K.4)")
            self.send(REPLY_TO[name], answer(name, obj))


def printer(enabled):
    """Print one message per line; the 256 cells of `mem` are shown sparse."""
    def show(direction, name, payload):
        if not enabled:
            return
        text = payload if isinstance(payload, str) else payload.decode("utf-8", "replace")
        try:
            obj = json.loads(text)
            if isinstance(obj, dict) and isinstance(obj.get("mem"), list):
                cells = {i: v for i, v in enumerate(obj["mem"]) if v != 0}
                obj["mem"] = f"<{len(obj['mem'])} cells, non-zero: {cells}>"
                text = json.dumps(obj, separators=(",", ":"), ensure_ascii=False)
        except ValueError:
            pass
        if len(text) > 300:
            text = text[:290] + " …"
        print(f"  {direction}  {name:<7} {text}")
    return show


# --- demo -----------------------------------------------------------------------


def demo(args, server):
    pbc = Path(args.program).read_bytes()
    mem = json.loads(Path(args.mem).read_text()) if args.mem else [0] * 256
    client = Client(server.connect(), printer(True))
    try:
        client.open()
        session = client.submit(pbc)

        def answer(name, request):
            if name == "SENSE":
                return {"value": args.sense}
            if name == "ACT":
                return {"ok": args.act == "ok"}
            return {"value": args.rand}

        result = client.exec(session, mem, args.budget, answer)
    finally:
        client.codec.pipe.close()
    print(f"\ngas_used={result['gas_used']} fault={result['fault']} "
          f"act={result.get('act')} trace={result['trace']}")
    return True


# --- check: replaying cases as corpus/FORMAT.md describes ---------------------------


def find_cases(paths):
    cases = []
    for path in map(Path, paths):
        if (path / "case.toml").is_file():
            cases.append(path)
        else:
            found = sorted(p.parent for p in path.rglob("case.toml"))
            if not found:
                raise Failure(f"no case.toml under {path}")
            cases.extend(found)
    return cases


def dense(sparse):
    mem = [0] * 256
    for cell, value in (sparse or {}).items():
        mem[int(cell)] = value
    return mem


def comparable(a, b):
    return a.split(".")[:2] == b.split(".")[:2]


def check_case(case_dir, server, verbose):
    """`(verdict, detail)` with verdict one of conform, divergent, incomparable, error."""
    spec = tomllib.loads((case_dir / "case.toml").read_text())
    pbc = (case_dir / "program.pbc").read_bytes()
    client = Client(server.connect(), printer(verbose))
    try:
        ready = client.open()
        if "load_error" in spec:
            try:
                session = client.submit(pbc)
            except Refused as refusal:
                note = "" if refusal.code == "bad_program" else f" (code `{refusal.code}`, K.8 says bad_program)"
                return "conform", f"refused{note}"
            return "divergent", f"SUBMIT got session {session!r}, expected a refusal: {spec['load_error']} (A.2)"

        expected = json.loads((case_dir / "expected.json").read_text())
        if not comparable(expected["spec_version"], ready.get("spec_version", "")):
            return "incomparable", f"expected {expected['spec_version']}, server is {ready.get('spec_version')}"
        session = client.submit(pbc)

        for number, (run, wanted) in enumerate(zip(spec.get("exec", []), expected["executions"])):
            calls = list(wanted["calls"])
            asked = []

            def answer(name, request):
                if not calls:
                    raise Mismatch(f"one {name} more than the {len(asked)} expected callbacks")
                script = calls.pop(0)
                asked.append(name)
                if script["call"] != name:
                    raise Mismatch(f"callback #{len(asked)}: {name} {request}, expected {script['call']}")
                if name == "SENSE" and request.get("k") != script["k"]:
                    raise Mismatch(f"callback #{len(asked)}: SENSE k={request.get('k')}, expected k={script['k']}")
                if name == "ACT" and (request.get("kind"), request.get("arg")) != (script["kind"], script["arg"]):
                    raise Mismatch(f"callback #{len(asked)}: ACT {request.get('kind')} {request.get('arg')}, "
                                   f"expected {script['kind']} {script['arg']}")
                if name == "SENSE":
                    return {"fault": script["fault"]} if "fault" in script else {"value": script["value"]}
                if name == "ACT":
                    return {"ok": script["ok"]}
                return {"value": script["value"]}

            try:
                result = client.exec(session, dense(run.get("mem")), run.get("budget", 1000), answer)
            except Mismatch as m:
                return "divergent", f"execution {number}: {m}"
            if calls:
                return "divergent", f"execution {number}: {len(calls)} expected callback(s) never asked, first {calls[0]}"
            for field in ("gas_used", "fault", "act", "trace", "mem"):
                if result.get(field) != wanted["result"][field]:
                    return "divergent", (f"execution {number}: {field} — expected "
                                         f"{short(wanted['result'][field])}, got {short(result.get(field))}")
        return "conform", ""
    except Refused as refusal:
        return "error", f"ERROR {refusal}"
    except Failure as failure:
        return "error", str(failure)
    finally:
        try:
            client.codec.pipe.close()
        except OSError:
            pass


class Mismatch(Exception):
    pass


def short(value):
    text = json.dumps(value)
    return text if len(text) <= 80 else text[:70] + " …"


def check(args, server):
    if tomllib is None:
        raise Failure("`check` needs Python 3.11 or later (tomllib)")
    cases = find_cases(args.paths)
    tally = {}
    for case_dir in cases:
        verdict, detail = check_case(case_dir, server, args.verbose)
        tally[verdict] = tally.get(verdict, 0) + 1
        mark = {"conform": ".", "divergent": "X", "incomparable": "~", "error": "!"}[verdict]
        print(f"{mark} {case_dir.name}" + (f" — {detail}" if detail and verdict != "conform" else ""))
    print(f"\n{tally.get('conform', 0)}/{len(cases)} conform, {tally.get('divergent', 0)} divergent, "
          f"{tally.get('incomparable', 0)} incomparable, {tally.get('error', 0)} error")
    return tally.get("conform", 0) == len(cases)


# --- entry point ----------------------------------------------------------------


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--palestre", default="target/debug/palestre", help="your binary (default: %(default)s)")
    parser.add_argument("--mode", choices=["tcp", "fifo"], default="tcp",
                        help="which form of `palestre exec` to start (default: %(default)s)")
    parser.add_argument("--connect", metavar="HOST:PORT",
                        help="use an `exec --listen` already running there instead of starting one")
    parser.add_argument("--timeout", type=float, default=10.0, help="seconds to wait for any answer")
    commands = parser.add_subparsers(dest="command", required=True)

    one = commands.add_parser("demo", help="one execution, every message shown")
    one.add_argument("program", help="a .pbc file")
    one.add_argument("--budget", type=int, default=1000)
    one.add_argument("--mem", help="a JSON file holding the 256 initial cells")
    one.add_argument("--sense", type=int, default=0, help="the value every SENSE gets")
    one.add_argument("--act", choices=["ok", "fail"], default="ok", help="the outcome every ACT gets")
    one.add_argument("--rand", type=int, default=42, help="the value every RAND gets")

    many = commands.add_parser("check", help="replay test cases and compare with expected.json")
    many.add_argument("paths", nargs="+", help="case directories, or trees holding some")
    many.add_argument("-v", "--verbose", action="store_true", help="show every message")

    args = parser.parse_args()
    server = None
    try:
        server = Server(args)
        ok = demo(args, server) if args.command == "demo" else check(args, server)
    except (Failure, Refused, OSError, ValueError) as e:
        print(f"demo-exec: {e}", file=sys.stderr)
        ok = False
    except KeyboardInterrupt:
        ok = False
    finally:
        if server:
            server.stop()
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
