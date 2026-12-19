//! Machine d'états par connexion et boucle du serveur — annexe K.4, K.8.

use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::num::NonZeroU16;

use serde::Serialize;
use thiserror::Error;

use crate::pbc::Program;
use crate::vm::{Machine, MEM_SIZE};

use super::env::RemoteEnv;
use super::frame::{
    read_frame_into, write_frame, FrameError, FrameType, MAX_CLIENT_FRAME_LEN, MAX_SERVER_FRAME_LEN,
};
use super::message::{
    action_name, parse_exec, parse_open, sha256_hex, validate_exec, validate_open, ActionResult,
    ErrorCode, ErrorPayload, Exec, Ready, ResultPayload, SessionInfo, ValidExec, PROTO_VERSION,
    SESSIONS_MAX, SPEC_NAME,
};

/// Erreur interne du serveur : E/S, JSON ou refus protocolaire à signaler.
#[derive(Debug, Error)]
pub(crate) enum NetError {
    /// Erreur d'entrée/sortie du transport.
    #[error("E/S : {0}")]
    Io(#[from] io::Error),
    /// Erreur de sérialisation JSON d'un message sortant.
    #[error("JSON : {0}")]
    Json(#[from] serde_json::Error),
    /// Erreur protocolaire ; `code` est un code de K.8.
    #[error("protocole : {} — {message}", code.as_str())]
    Protocol {
        /// Code K.8 à renvoyer au client.
        code: ErrorCode,
        /// Message libre.
        message: String,
    },
    /// La connexion s'est fermée proprement ou a été coupée.
    #[error("connexion fermée")]
    Closed,
    /// Incohérence interne (ne devrait jamais survenir).
    #[error("erreur interne : {0}")]
    Internal(&'static str),
}

/// Démarre le serveur d'exécution distante sur `addr` (K.0).
///
/// Le serveur est séquentiel : il accepte une connexion, la sert jusqu'à sa fermeture,
/// puis passe à la suivante. Une erreur sur une connexion n'arrête pas le serveur.
pub fn serve(addr: SocketAddr) -> io::Result<()> {
    let listener = TcpListener::bind(addr)?;
    serve_listener(listener)
}

/// Sert séquentiellement les connexions d'un écouteur déjà lié.
///
/// Utile aux tests et à une intégration qui choisit elle-même son port (`127.0.0.1:0`).
pub fn serve_listener(listener: TcpListener) -> io::Result<()> {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                if let Err(err) = handle_connection(stream) {
                    eprintln!("palestre: connexion : {err}");
                }
            }
            Err(err) => eprintln!("palestre: acceptation : {err}"),
        }
    }
    Ok(())
}

fn handle_connection(stream: TcpStream) -> Result<(), NetError> {
    match Connection::new(stream).run() {
        Err(NetError::Closed) => Ok(()),
        other => other,
    }
}

/// Les états de K.4 ; `Executing` n'est actif que pendant l'appel à la machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Avant `OPEN` : seul `OPEN` est accepté, il répond `READY`.
    Greeting,
    /// Session ouverte : `SUBMIT` et `EXEC` sont acceptés.
    Idle,
    /// Exécution en vol : seul le rappel en cours est lu par `RemoteEnv`.
    Executing,
}

struct Session {
    id: String,
    program: Program,
}

struct Connection {
    stream: TcpStream,
    state: State,
    sessions: Vec<Session>,
    next_session_id: u64,
    send_buf: Vec<u8>,
    recv_buf: Vec<u8>,
}

impl Connection {
    fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            state: State::Greeting,
            sessions: Vec::new(),
            next_session_id: 0,
            send_buf: Vec::with_capacity(1024),
            recv_buf: Vec::with_capacity(MAX_CLIENT_FRAME_LEN),
        }
    }

    fn run(mut self) -> Result<(), NetError> {
        loop {
            match self.state {
                State::Greeting => self.greeting()?,
                State::Idle => self.idle()?,
                State::Executing => {
                    return Err(NetError::Internal("état Executing hors exécution"));
                }
            }
        }
    }

    fn greeting(&mut self) -> Result<(), NetError> {
        let kind = self.read_kind()?;
        if kind != FrameType::Open {
            return self.refuse(
                ErrorCode::UnexpectedMessage,
                "OPEN attendu en état Greeting",
            );
        }
        let open = match parse_open(&self.recv_buf) {
            Ok(open) => open,
            Err(err) => return self.refuse(err.code, &err.message),
        };
        if let Err(err) = validate_open(open) {
            return self.refuse(err.code, &err.message);
        }
        let ready = Ready {
            proto: PROTO_VERSION,
            spec: SPEC_NAME,
            spec_version: crate::SPEC_VERSION,
            sessions_max: SESSIONS_MAX,
        };
        self.send_json(FrameType::Ready, &ready)?;
        self.state = State::Idle;
        Ok(())
    }

    fn idle(&mut self) -> Result<(), NetError> {
        let kind = self.read_kind()?;
        match kind {
            FrameType::Submit => self.submit(),
            FrameType::Exec => self.execute(),
            _ => self.refuse(
                ErrorCode::UnexpectedMessage,
                "SUBMIT ou EXEC attendu en état Idle",
            ),
        }
    }

    fn read_kind(&mut self) -> Result<FrameType, NetError> {
        match read_frame_into(&mut self.stream, MAX_CLIENT_FRAME_LEN, &mut self.recv_buf) {
            Ok(Some(kind)) => Ok(kind),
            Ok(None) => Err(NetError::Closed),
            Err(FrameError::BadType(code)) => {
                let message = format!("type de trame inconnu : {code:#04x}");
                Err(self.refuse_error(ErrorCode::BadFrame, &message))
            }
            Err(FrameError::LengthOutOfBounds { len, max }) => {
                let message = format!("longueur de trame hors bornes : {len} > {max}");
                Err(self.refuse_error(ErrorCode::BadFrame, &message))
            }
            Err(FrameError::Io(err)) => Err(NetError::Io(err)),
            Err(FrameError::Truncated) => Err(NetError::Closed),
        }
    }
}

impl Connection {
    fn submit(&mut self) -> Result<(), NetError> {
        if self.sessions.len() >= SESSIONS_MAX {
            return self.refuse(ErrorCode::TooManySessions, "sessions_max atteint");
        }
        let program = match Program::load(&self.recv_buf) {
            Ok(program) => program,
            Err(fault) => {
                let message = format!("programme refusé : {fault}");
                return self.refuse(ErrorCode::BadProgram, &message);
            }
        };
        let sha256 = sha256_hex(&self.recv_buf);
        let code_len = program.code_len();
        self.next_session_id = self.next_session_id.saturating_add(1);
        let id = self.next_session_id.to_string();
        let info = SessionInfo {
            session: &id,
            pbc_sha256: &sha256,
            code_len,
        };
        self.sessions.push(Session {
            id: id.clone(),
            program,
        });
        self.send_json(FrameType::Session, &info)
    }

    fn execute(&mut self) -> Result<(), NetError> {
        let exec: Exec = match parse_exec(&self.recv_buf) {
            Ok(exec) => exec,
            Err(err) => return self.refuse(err.code, &err.message),
        };
        let valid = match validate_exec(exec) {
            Ok(valid) => valid,
            Err(err) => return self.refuse(err.code, &err.message),
        };
        let session_index = match self
            .sessions
            .iter()
            .position(|session| session.id.as_str() == valid.session.as_str())
        {
            Some(index) => index,
            None => return self.refuse(ErrorCode::NoSuchSession, "session inconnue"),
        };
        let ValidExec { mem, budget, .. } = valid;
        let program = match self.sessions.get(session_index) {
            Some(session) => &session.program,
            None => return Err(NetError::Internal("session introuvable")),
        };
        self.send_buf.clear();
        self.send_buf.reserve(result_capacity(budget));
        let mut machine = Machine::new(mem);
        self.state = State::Executing;
        let outcome = {
            let mut env = RemoteEnv::new(&mut self.stream, &mut self.send_buf, &mut self.recv_buf);
            machine.run(program, budget, &mut env)
        };
        self.state = State::Idle;
        match outcome {
            Ok(turn) => {
                let act = match turn.action {
                    Some(action) => {
                        let kind = match action_name(action.kind) {
                            Some(kind) => kind,
                            None => return Err(NetError::Internal("genre d'action inconnu")),
                        };
                        Some(ActionResult {
                            kind,
                            arg: action.arg,
                            ok: action.ok,
                        })
                    }
                    None => None,
                };
                let mem: &[i64] = turn.memory;
                let payload = ResultPayload {
                    mem,
                    gas_used: turn.gas_used,
                    fault: turn.fault,
                    act,
                    trace: turn.trace,
                };
                self.send_json(FrameType::Result, &payload)
            }
            Err(NetError::Protocol { code, message }) => Err(self.refuse_error(code, &message)),
            Err(NetError::Closed) => Err(NetError::Closed),
            Err(NetError::Io(err)) => Err(NetError::Io(err)),
            Err(NetError::Json(err)) => Err(NetError::Json(err)),
            Err(NetError::Internal(message)) => Err(NetError::Internal(message)),
        }
    }

    fn send_json<T: Serialize>(&mut self, kind: FrameType, value: &T) -> Result<(), NetError> {
        self.send_buf.clear();
        serde_json::to_writer(&mut self.send_buf, value)?;
        write_frame(&mut self.stream, kind, self.send_buf.as_slice()).map_err(write_error)
    }

    fn send_error(&mut self, code: ErrorCode, message: &str) -> Result<(), NetError> {
        let payload = ErrorPayload {
            code: code.as_str(),
            message,
        };
        self.send_json(FrameType::Error, &payload)
    }

    fn refuse(&mut self, code: ErrorCode, message: &str) -> Result<(), NetError> {
        self.send_error(code, message)?;
        if code.closes() {
            Err(NetError::Protocol {
                code,
                message: message.to_string(),
            })
        } else {
            Ok(())
        }
    }

    fn refuse_error(&mut self, code: ErrorCode, message: &str) -> NetError {
        match self.send_error(code, message) {
            Ok(()) => NetError::Protocol {
                code,
                message: message.to_string(),
            },
            Err(err) => err,
        }
    }
}

/// Traduit une erreur de cadrage en erreur du serveur (partagé avec `RemoteEnv`).
pub(crate) fn write_error(err: FrameError) -> NetError {
    match err {
        FrameError::Io(io) => NetError::Io(io),
        FrameError::BadType(_) | FrameError::LengthOutOfBounds { .. } | FrameError::Truncated => {
            NetError::Internal("écriture de trame invalide")
        }
    }
}

/// Capacité du tampon `send_buf` réservée avant un `EXEC` : de quoi écrire le `RESULT`.
fn result_capacity(budget: NonZeroU16) -> usize {
    const PER_ENTRY: usize = 21;
    const FIXED: usize = 1024;
    let entries = MEM_SIZE.saturating_add(usize::from(budget.get()));
    entries
        .saturating_mul(PER_ENTRY)
        .saturating_add(FIXED)
        .min(MAX_SERVER_FRAME_LEN)
}
