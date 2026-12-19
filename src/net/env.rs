//! Adaptateur des rappels `SENSE`, `ACT` et `RAND` vers le client (K.6).

use std::net::TcpStream;

use serde::Serialize;

use crate::fault::Fault;
use crate::vm::Env;

use super::frame::{read_frame_into, write_frame, FrameError, FrameType, MAX_CLIENT_FRAME_LEN};
use super::message::{
    action_name, parse_acted, parse_drew, parse_sensed, Act, ErrorCode, ProtocolError, Sense,
};
use super::server::{write_error, NetError};

/// `Env` qui pose chaque rappel au client et lit sa réplique exacte (K.6).
///
/// Les tampons appartiennent à la connexion : `send_buf` est réservé avant le tour (au moins
/// de quoi écrire le `RESULT`), `recv_buf` a la capacité maximale d'une trame client. Sur le
/// chemin nominal, aucune allocation n'a lieu pendant les rappels.
pub(crate) struct RemoteEnv<'a> {
    stream: &'a mut TcpStream,
    send_buf: &'a mut Vec<u8>,
    recv_buf: &'a mut Vec<u8>,
}

impl<'a> RemoteEnv<'a> {
    /// Crée l'adaptateur sur les tampons de la connexion.
    pub(crate) fn new(
        stream: &'a mut TcpStream,
        send_buf: &'a mut Vec<u8>,
        recv_buf: &'a mut Vec<u8>,
    ) -> Self {
        Self {
            stream,
            send_buf,
            recv_buf,
        }
    }

    fn send_json<T: Serialize>(&mut self, kind: FrameType, value: &T) -> Result<(), NetError> {
        self.send_buf.clear();
        serde_json::to_writer(&mut *self.send_buf, value)?;
        write_frame(self.stream, kind, self.send_buf.as_slice()).map_err(write_error)
    }

    fn recv_expected(&mut self, expected: FrameType) -> Result<(), NetError> {
        match read_frame_into(self.stream, MAX_CLIENT_FRAME_LEN, self.recv_buf) {
            Ok(Some(kind)) if kind == expected => Ok(()),
            Ok(Some(kind)) => Err(NetError::Protocol {
                code: ErrorCode::UnexpectedMessage,
                message: format!("{} attendu, reçu {}", expected.name(), kind.name()),
            }),
            Ok(None) => Err(NetError::Closed),
            Err(FrameError::BadType(code)) => Err(NetError::Protocol {
                code: ErrorCode::BadFrame,
                message: format!("type de trame inconnu : {code:#04x}"),
            }),
            Err(FrameError::LengthOutOfBounds { len, max }) => Err(NetError::Protocol {
                code: ErrorCode::BadFrame,
                message: format!("longueur de trame hors bornes : {len} > {max}"),
            }),
            Err(FrameError::Io(err)) => Err(NetError::Io(err)),
            Err(FrameError::Truncated) => Err(NetError::Closed),
        }
    }
}

impl Env for RemoteEnv<'_> {
    type Error = NetError;

    fn sense(&mut self, sensor: u8) -> Result<Result<i64, Fault>, NetError> {
        self.send_json(FrameType::Sense, &Sense { k: sensor })?;
        self.recv_expected(FrameType::Sensed)?;
        parse_sensed(self.recv_buf.as_slice()).map_err(protocol_error)
    }

    fn act(&mut self, kind: u8, arg: i64) -> Result<bool, NetError> {
        let name = action_name(kind).ok_or(NetError::Internal("genre d'action inconnu"))?;
        self.send_json(FrameType::Act, &Act { kind: name, arg })?;
        self.recv_expected(FrameType::Acted)?;
        parse_acted(self.recv_buf.as_slice()).map_err(protocol_error)
    }

    fn rand(&mut self) -> Result<i64, NetError> {
        self.send_buf.clear();
        self.send_buf.extend_from_slice(b"{}");
        write_frame(self.stream, FrameType::Rand, self.send_buf.as_slice()).map_err(write_error)?;
        self.recv_expected(FrameType::Drew)?;
        parse_drew(self.recv_buf.as_slice()).map_err(protocol_error)
    }
}

fn protocol_error(err: ProtocolError) -> NetError {
    NetError::Protocol {
        code: err.code,
        message: err.message,
    }
}
