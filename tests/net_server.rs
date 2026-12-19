//! Tests d'intégration du serveur K : un client TCP indépendant pilote `serve_listener`.
//!
//! Le client ci-dessous réimplémente le cadrage et les messages K.2–K.3 sans utiliser les
//! types internes de `net` : il éprouve le serveur par le fil, comme le fera un autre groupe.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::thread;

use palestre::pbc::{Instr, Program};
use palestre::SPEC_VERSION;
use serde_json::{json, Value};

const OPEN: u8 = 0x11;
const READY: u8 = 0x12;
const SUBMIT: u8 = 0x13;
const SESSION: u8 = 0x14;
const EXEC: u8 = 0x15;
const SENSE: u8 = 0x16;
const SENSED: u8 = 0x17;
const ACT: u8 = 0x18;
const ACTED: u8 = 0x19;
const RAND: u8 = 0x1A;
const DREW: u8 = 0x1B;
const RESULT: u8 = 0x1C;
const ERROR: u8 = 0x1D;

fn spawn_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        let _ = palestre::net::serve_listener(listener);
    });
    addr
}

fn program(constants: Vec<i64>, instructions: &[Instr]) -> Program {
    let mut code = Vec::new();
    for instr in instructions {
        instr.encode(&mut code);
    }
    Program::new(constants, code).unwrap()
}

fn empty_mem() -> [i64; 256] {
    [0i64; 256]
}

enum Reply {
    Sensed(i64),
    SensedFault(&'static str),
    Acted(bool),
    Drew(i64),
    Raw(u8, &'static str),
}

enum Outcome {
    Result(Value),
    Error(Value),
}

fn result_of(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Result(value) => value,
        Outcome::Error(value) => panic!("ERROR inattendu : {value}"),
    }
}

fn error_of(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Error(value) => value,
        Outcome::Result(value) => panic!("RESULT inattendu : {value}"),
    }
}

struct Client {
    stream: TcpStream,
}

impl Client {
    fn connect(addr: SocketAddr) -> Self {
        Self {
            stream: TcpStream::connect(addr).unwrap(),
        }
    }

    fn send_frame(&mut self, kind: u8, payload: &[u8]) {
        self.stream.write_all(&[kind]).unwrap();
        self.stream
            .write_all(&(payload.len() as u32).to_be_bytes())
            .unwrap();
        self.stream.write_all(payload).unwrap();
        self.stream.flush().unwrap();
    }

    fn send_json(&mut self, kind: u8, value: &Value) {
        let payload = serde_json::to_vec(value).unwrap();
        self.send_frame(kind, &payload);
    }

    fn read_frame(&mut self) -> Option<(u8, Vec<u8>)> {
        let mut header = [0u8; 5];
        if let Err(err) = self.stream.read_exact(&mut header) {
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                return None;
            }
            panic!("lecture de l'en-tête : {err}");
        }
        let kind = header[0];
        let len = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;
        let mut payload = vec![0u8; len];
        self.stream.read_exact(&mut payload).unwrap();
        Some((kind, payload))
    }

    fn read_json(&mut self) -> (u8, Value) {
        let (kind, payload) = self.read_frame().expect("trame attendue");
        let value = serde_json::from_slice(&payload)
            .unwrap_or_else(|err| panic!("JSON invalide pour la trame {kind:#04x} : {err}"));
        (kind, value)
    }

    fn open(&mut self) -> Value {
        self.send_json(OPEN, &json!({ "proto": 1 }));
        let (kind, value) = self.read_json();
        assert_eq!(kind, READY, "réponse inattendue à OPEN : {value}");
        value
    }

    fn submit_ok(&mut self, program: &Program) -> String {
        self.send_frame(SUBMIT, &program.encode());
        let (kind, value) = self.read_json();
        assert_eq!(kind, SESSION, "réponse inattendue à SUBMIT : {value}");
        value["session"].as_str().unwrap().to_string()
    }

    fn expect_error(&mut self, code: &str) -> Value {
        let (kind, value) = self.read_json();
        assert_eq!(kind, ERROR, "ERROR attendu, reçu {kind:#04x} : {value}");
        assert_eq!(value["code"], code, "code d'erreur inattendu : {value}");
        value
    }

    fn expect_closed(&mut self) {
        assert!(
            self.read_frame().is_none(),
            "la connexion devrait être fermée"
        );
    }

    fn exec(
        &mut self,
        session: &str,
        mem: &[i64],
        budget: u32,
        replies: &[Reply],
    ) -> (Outcome, Vec<(u8, Value)>) {
        self.send_json(
            EXEC,
            &json!({ "session": session, "mem": mem.to_vec(), "budget": budget }),
        );
        let mut callbacks = Vec::new();
        let mut next_reply = 0usize;
        loop {
            let (kind, value) = self.read_json();
            match kind {
                SENSE | ACT | RAND => {
                    callbacks.push((kind, value));
                    let reply = replies.get(next_reply).expect("réponse scriptée manquante");
                    next_reply += 1;
                    match reply {
                        Reply::Sensed(v) => self.send_json(SENSED, &json!({ "value": v })),
                        Reply::SensedFault(f) => self.send_json(SENSED, &json!({ "fault": f })),
                        Reply::Acted(ok) => self.send_json(ACTED, &json!({ "ok": ok })),
                        Reply::Drew(v) => self.send_json(DREW, &json!({ "value": v })),
                        Reply::Raw(kind, payload) => self.send_frame(*kind, payload.as_bytes()),
                    }
                }
                RESULT => return (Outcome::Result(value), callbacks),
                ERROR => return (Outcome::Error(value), callbacks),
                other => panic!("trame inattendue pendant EXEC : {other:#04x} ({value})"),
            }
        }
    }
}

#[test]
fn ready_advertises_protocol_spec_and_sessions() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    let ready = client.open();
    assert_eq!(ready["proto"].as_u64(), Some(1));
    assert_eq!(ready["spec"].as_str(), Some("PBC1"));
    assert_eq!(ready["spec_version"].as_str(), Some(SPEC_VERSION));
    assert_eq!(ready["sessions_max"].as_u64(), Some(16));
}

#[test]
fn sense_then_trace_round_trip() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Sense(0), Instr::Trace, Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let (outcome, callbacks) = client.exec(&session, &mem, 100, &[Reply::Sensed(42)]);
    let result = result_of(outcome);
    assert_eq!(callbacks, vec![(SENSE, json!({ "k": 0 }))]);
    assert_eq!(result["gas_used"], json!(9));
    assert_eq!(result["fault"], Value::Null);
    assert_eq!(result["trace"], json!([42]));
    assert_eq!(result["act"], Value::Null);
    assert_eq!(result["mem"].as_array().unwrap().len(), 256);
}

#[test]
fn act_move_round_trip() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::PushI16(0), Instr::Act(0), Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let (outcome, callbacks) = client.exec(&session, &mem, 100, &[Reply::Acted(true)]);
    let result = result_of(outcome);
    assert_eq!(callbacks, vec![(ACT, json!({ "kind": "MOVE", "arg": 0 }))]);
    assert_eq!(result["gas_used"], json!(13));
    assert_eq!(
        result["act"],
        json!({ "kind": "MOVE", "arg": 0, "ok": true })
    );
    assert_eq!(result["fault"], Value::Null);
}

#[test]
fn rand_round_trip() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Rand, Instr::Trace, Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let (outcome, callbacks) = client.exec(&session, &mem, 100, &[Reply::Drew(7)]);
    let result = result_of(outcome);
    assert_eq!(callbacks, vec![(RAND, json!({}))]);
    assert_eq!(result["gas_used"], json!(6));
    assert_eq!(result["trace"], json!([7]));
}

#[test]
fn already_acted_does_not_call_twice() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(
        vec![],
        &[
            Instr::PushI16(0),
            Instr::Act(0),
            Instr::Drop,
            Instr::Act(0),
            Instr::Halt,
        ],
    );
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let (outcome, callbacks) = client.exec(&session, &mem, 100, &[Reply::Acted(true)]);
    let result = result_of(outcome);
    assert_eq!(callbacks.len(), 1);
    assert_eq!(result["fault"], json!("AlreadyActed"));
    assert_eq!(
        result["act"],
        json!({ "kind": "MOVE", "arg": 0, "ok": true })
    );
    assert_eq!(result["gas_used"], json!(26));
}

#[test]
fn session_is_reusable() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    for _ in 0..2 {
        let (outcome, callbacks) = client.exec(&session, &mem, 1, &[]);
        let result = result_of(outcome);
        assert!(callbacks.is_empty());
        assert_eq!(result["fault"], Value::Null);
        assert_eq!(result["gas_used"], json!(0));
    }
}

#[test]
fn bad_program_is_reported_then_closed() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    client.send_frame(SUBMIT, b"not a pbc");
    client.expect_error("bad_program");
    client.expect_closed();
}

#[test]
fn open_bad_proto_is_reported_then_closed() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.send_json(OPEN, &json!({ "proto": 2 }));
    client.expect_error("bad_proto");
    client.expect_closed();
}

#[test]
fn unexpected_message_in_greeting() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    let p = program(vec![], &[Instr::Halt]);
    client.send_frame(SUBMIT, &p.encode());
    client.expect_error("unexpected_message");
    client.expect_closed();
}

#[test]
fn unknown_frame_type_is_bad_frame() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.send_frame(0x10, b"");
    client.expect_error("bad_frame");
    client.expect_closed();
}

#[test]
fn length_over_bound_is_bad_frame_before_payload() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    client.stream.write_all(&[SUBMIT]).unwrap();
    client.stream.write_all(&98_308u32.to_be_bytes()).unwrap();
    client.stream.flush().unwrap();
    client.expect_error("bad_frame");
    client.expect_closed();
}

#[test]
fn no_such_session_keeps_connection() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let mem = empty_mem();
    let (outcome, _) = client.exec("1", &mem, 10, &[]);
    assert_eq!(error_of(outcome)["code"], json!("no_such_session"));
    let session = client.submit_ok(&program(vec![], &[Instr::Halt]));
    assert_eq!(session, "1");
    let (outcome, _) = client.exec(&session, &mem, 1, &[]);
    assert_eq!(result_of(outcome)["fault"], Value::Null);
}

#[test]
fn too_many_sessions_keeps_connection() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    let ready = client.open();
    let max = ready["sessions_max"].as_u64().unwrap() as usize;
    let p = program(vec![], &[Instr::Halt]);
    let mut first = String::new();
    for index in 0..max {
        let id = client.submit_ok(&p);
        if index == 0 {
            first = id;
        }
    }
    client.send_frame(SUBMIT, &p.encode());
    client.expect_error("too_many_sessions");
    let mem = empty_mem();
    let (outcome, _) = client.exec(&first, &mem, 1, &[]);
    assert_eq!(result_of(outcome)["fault"], Value::Null);
}

#[test]
fn exec_bad_memory_is_reported_then_closed() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let session = client.submit_ok(&program(vec![], &[Instr::Halt]));
    let short = [0i64; 255];
    let (outcome, _) = client.exec(&session, &short, 10, &[]);
    assert_eq!(error_of(outcome)["code"], json!("bad_memory"));
    client.expect_closed();
}

#[test]
fn exec_bad_budget_is_reported_then_closed() {
    for budget in [0u32, 65_536] {
        let addr = spawn_server();
        let mut client = Client::connect(addr);
        client.open();
        let session = client.submit_ok(&program(vec![], &[Instr::Halt]));
        let mem = empty_mem();
        let (outcome, _) = client.exec(&session, &mem, budget, &[]);
        assert_eq!(
            error_of(outcome)["code"],
            json!("bad_budget"),
            "budget {budget}"
        );
        client.expect_closed();
    }
}

#[test]
fn session_id_must_match_charset() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let mem = empty_mem();
    let (outcome, _) = client.exec("a b", &mem, 10, &[]);
    assert_eq!(error_of(outcome)["code"], json!("bad_frame"));
    client.expect_closed();
}

#[test]
fn session_checksum_is_lowercase_hex() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Halt]);
    client.send_frame(SUBMIT, &p.encode());
    let (kind, value) = client.read_json();
    assert_eq!(kind, SESSION);
    let sha = value["pbc_sha256"].as_str().unwrap();
    assert_eq!(sha.len(), 64);
    assert!(sha
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(value["code_len"], json!(1));
}

#[test]
fn callback_wrong_type_is_unexpected_message() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Sense(0), Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let replies = [Reply::Raw(ACTED, r#"{"ok":true}"#)];
    let (outcome, callbacks) = client.exec(&session, &mem, 100, &replies);
    assert_eq!(callbacks.len(), 1);
    assert_eq!(error_of(outcome)["code"], json!("unexpected_message"));
    client.expect_closed();
}

#[test]
fn callback_invalid_json_is_bad_frame() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Sense(0), Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let replies = [Reply::Raw(SENSED, "not json")];
    let (outcome, _) = client.exec(&session, &mem, 100, &replies);
    assert_eq!(error_of(outcome)["code"], json!("bad_frame"));
    client.expect_closed();
}

#[test]
fn sensed_bad_header_is_bad_frame() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Sense(0), Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let replies = [Reply::Raw(SENSED, r#"{"fault":"BadHeader"}"#)];
    let (outcome, _) = client.exec(&session, &mem, 100, &replies);
    assert_eq!(error_of(outcome)["code"], json!("bad_frame"));
    client.expect_closed();
}

#[test]
fn sensed_both_value_and_fault_is_bad_frame() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Sense(0), Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let replies = [Reply::Raw(SENSED, r#"{"value":1,"fault":"BadSensor"}"#)];
    let (outcome, _) = client.exec(&session, &mem, 100, &replies);
    assert_eq!(error_of(outcome)["code"], json!("bad_frame"));
    client.expect_closed();
}

#[test]
fn sensed_fault_is_a_turn_fault() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    let p = program(vec![], &[Instr::Sense(99), Instr::Halt]);
    let session = client.submit_ok(&p);
    let mem = empty_mem();
    let (outcome, callbacks) = client.exec(&session, &mem, 100, &[Reply::SensedFault("BadSensor")]);
    let result = result_of(outcome);
    assert_eq!(callbacks, vec![(SENSE, json!({ "k": 99 }))]);
    assert_eq!(result["fault"], json!("BadSensor"));
    assert_eq!(result["gas_used"], json!(8));
}

#[test]
fn truncated_frame_closes_silently() {
    let addr = spawn_server();
    let mut client = Client::connect(addr);
    client.open();
    client.stream.write_all(&[SUBMIT]).unwrap();
    client.stream.write_all(&10u32.to_be_bytes()).unwrap();
    client.stream.write_all(&[0, 1, 2]).unwrap();
    client.stream.flush().unwrap();
    client.stream.shutdown(Shutdown::Write).unwrap();
    assert!(
        client.read_frame().is_none(),
        "une coupure ne produit pas d'ERROR"
    );
}
