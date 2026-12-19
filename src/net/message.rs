//! Messages K.3, codes d'erreur K.8 et validation des champs.
//!
//! Les types JSON sont sérialisés/désérialisés avec `serde_json`, autorisé pour le réseau
//! (README §3). Aucun de ces types n'entre dans la boucle interne de la VM.

use std::num::NonZeroU16;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::fault::Fault;
use crate::vm::MEM_SIZE;

/// Version du protocole de cadrage (`proto` de `OPEN` et `READY`, K.3).
pub(crate) const PROTO_VERSION: u32 = 1;
/// Nom de la spécification annoncée dans `READY` (K.3).
pub(crate) const SPEC_NAME: &str = "PBC1";
/// Nombre maximal de sessions ouvertes sur une connexion (borne K.7, annoncée dans `READY`).
pub(crate) const SESSIONS_MAX: usize = 16;

/// Longueur maximale d'un identifiant de session (K.4).
const SESSION_MAX_LEN: usize = 64;
/// Les noms d'action de E.4, indexés par le numéro `k` de `ACT k`.
const ACTION_NAMES: [&str; 4] = ["MOVE", "TAKE", "DROP", "EAT"];

/// Nom du genre d'action, ou `None` si `kind` sort de `0..=3`.
pub(crate) fn action_name(kind: u8) -> Option<&'static str> {
    ACTION_NAMES.get(usize::from(kind)).copied()
}

/// SHA-256 en hexadécimal minuscule sur 64 caractères (convention 0 de la spec, K.3).
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let raw: &[u8] = digest.as_ref();
    let mut out = String::with_capacity(64);
    for &byte in raw {
        let hi = HEX.get(usize::from(byte >> 4)).copied().unwrap_or(b'0');
        let lo = HEX.get(usize::from(byte & 0x0f)).copied().unwrap_or(b'0');
        out.push(char::from(hi));
        out.push(char::from(lo));
    }
    out
}

/// Les huit codes d'erreur de K.8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorCode {
    /// `len` hors bornes, `type` inconnu, JSON invalide, `session` mal formé.
    BadFrame,
    /// Version de protocole non gérée.
    BadProto,
    /// Les octets de `SUBMIT` ne passent pas le chargeur (A.1).
    BadProgram,
    /// `sessions_max` déjà atteint.
    TooManySessions,
    /// `EXEC` nomme une session inconnue de cette connexion.
    NoSuchSession,
    /// `mem` n'a pas exactement 256 valeurs.
    BadMemory,
    /// `budget` nul ou hors de `1..=65535`.
    BadBudget,
    /// Trame valide, mais interdite dans l'état courant (K.4).
    UnexpectedMessage,
}

impl ErrorCode {
    /// La chaîne exacte du champ `code` de `ERROR` (K.8).
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::BadFrame => "bad_frame",
            Self::BadProto => "bad_proto",
            Self::BadProgram => "bad_program",
            Self::TooManySessions => "too_many_sessions",
            Self::NoSuchSession => "no_such_session",
            Self::BadMemory => "bad_memory",
            Self::BadBudget => "bad_budget",
            Self::UnexpectedMessage => "unexpected_message",
        }
    }

    /// Vrai si l'`ERROR` ferme la connexion (K.8).
    pub(crate) const fn closes(self) -> bool {
        !matches!(self, Self::TooManySessions | Self::NoSuchSession)
    }
}

/// Une erreur de validation destinée à devenir un `ERROR` de K.8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProtocolError {
    /// Code K.8 correspondant.
    pub(crate) code: ErrorCode,
    /// Message libre accompagnant l'`ERROR`.
    pub(crate) message: String,
}

impl ProtocolError {
    /// Construit une erreur de protocole.
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Charge utile de `OPEN` (K.3). Le champ optionnel `client` est ignoré.
#[derive(Debug, Deserialize)]
pub(crate) struct Open {
    pub(crate) proto: i64,
}

/// Charge utile de `EXEC` (K.3), avant validation.
#[derive(Debug, Deserialize)]
pub(crate) struct Exec {
    pub(crate) session: String,
    pub(crate) mem: Vec<i64>,
    pub(crate) budget: i64,
}

/// Charge utile de `SENSED` : `value` ou `fault`, jamais les deux (K.3).
#[derive(Debug, Deserialize)]
pub(crate) struct Sensed {
    #[serde(default)]
    pub(crate) value: Option<i64>,
    #[serde(default)]
    pub(crate) fault: Option<Fault>,
}

/// Charge utile de `ACTED`.
#[derive(Debug, Deserialize)]
pub(crate) struct Acted {
    pub(crate) ok: bool,
}

/// Charge utile de `DREW`.
#[derive(Debug, Deserialize)]
pub(crate) struct Drew {
    pub(crate) value: i64,
}

/// Charge utile de `READY`.
#[derive(Debug, Serialize)]
pub(crate) struct Ready<'a> {
    pub(crate) proto: u32,
    pub(crate) spec: &'a str,
    pub(crate) spec_version: &'a str,
    pub(crate) sessions_max: usize,
}

/// Charge utile de `SESSION`.
#[derive(Debug, Serialize)]
pub(crate) struct SessionInfo<'a> {
    pub(crate) session: &'a str,
    pub(crate) pbc_sha256: &'a str,
    pub(crate) code_len: usize,
}

/// Charge utile de `SENSE`.
#[derive(Debug, Serialize)]
pub(crate) struct Sense {
    pub(crate) k: u8,
}

/// Charge utile de `ACT`.
#[derive(Debug, Serialize)]
pub(crate) struct Act<'a> {
    pub(crate) kind: &'a str,
    pub(crate) arg: i64,
}

/// L'action consignée dans `RESULT.act` (K.3).
#[derive(Debug, Serialize)]
pub(crate) struct ActionResult<'a> {
    pub(crate) kind: &'a str,
    pub(crate) arg: i64,
    pub(crate) ok: bool,
}

/// Charge utile de `RESULT` (K.3).
#[derive(Debug, Serialize)]
pub(crate) struct ResultPayload<'a> {
    pub(crate) mem: &'a [i64],
    pub(crate) gas_used: u16,
    pub(crate) fault: Option<Fault>,
    pub(crate) act: Option<ActionResult<'a>>,
    pub(crate) trace: &'a [i64],
}

/// Charge utile de `ERROR` (K.3, K.8).
#[derive(Debug, Serialize)]
pub(crate) struct ErrorPayload<'a> {
    pub(crate) code: &'a str,
    pub(crate) message: &'a str,
}

fn parse_json<T: DeserializeOwned>(payload: &[u8], what: &str) -> Result<T, ProtocolError> {
    serde_json::from_slice(payload)
        .map_err(|err| ProtocolError::new(ErrorCode::BadFrame, format!("{what} : {err}")))
}

/// Lit la charge utile d'`OPEN`.
pub(crate) fn parse_open(payload: &[u8]) -> Result<Open, ProtocolError> {
    parse_json(payload, "OPEN")
}

/// Lit la charge utile d'`EXEC`.
pub(crate) fn parse_exec(payload: &[u8]) -> Result<Exec, ProtocolError> {
    parse_json(payload, "EXEC")
}

/// Lit `SENSED` et applique la règle `value` xor `fault`, sans `BadHeader` (K.3).
pub(crate) fn parse_sensed(payload: &[u8]) -> Result<Result<i64, Fault>, ProtocolError> {
    let sensed: Sensed = parse_json(payload, "SENSED")?;
    match (sensed.value, sensed.fault) {
        (Some(value), None) => Ok(Ok(value)),
        (None, Some(fault)) if fault != Fault::BadHeader => Ok(Err(fault)),
        (None, Some(_)) => Err(ProtocolError::new(
            ErrorCode::BadFrame,
            "SENSED : une faute de chargement n'est jamais une faute de tour",
        )),
        _ => Err(ProtocolError::new(
            ErrorCode::BadFrame,
            "SENSED : exactement un des champs value et fault",
        )),
    }
}

/// Lit la charge utile d'`ACTED`.
pub(crate) fn parse_acted(payload: &[u8]) -> Result<bool, ProtocolError> {
    Ok(parse_json::<Acted>(payload, "ACTED")?.ok)
}

/// Lit la charge utile de `DREW`.
pub(crate) fn parse_drew(payload: &[u8]) -> Result<i64, ProtocolError> {
    Ok(parse_json::<Drew>(payload, "DREW")?.value)
}

/// Vérifie que `proto` est la version gérée (K.8 : `bad_proto`).
pub(crate) fn validate_open(open: Open) -> Result<(), ProtocolError> {
    if open.proto == i64::from(PROTO_VERSION) {
        Ok(())
    } else {
        Err(ProtocolError::new(
            ErrorCode::BadProto,
            format!("version de protocole non gérée : {}", open.proto),
        ))
    }
}

/// Vérifie qu'un identifiant de session respecte K.4.
pub(crate) fn validate_session(session: &str) -> Result<(), ProtocolError> {
    let bytes = session.as_bytes();
    let valid_len = (1..=SESSION_MAX_LEN).contains(&bytes.len());
    let valid_chars = bytes
        .iter()
        .all(|byte| matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'));
    if valid_len && valid_chars {
        Ok(())
    } else {
        Err(ProtocolError::new(
            ErrorCode::BadFrame,
            "session hors du jeu de caractères autorisé",
        ))
    }
}

/// Une `EXEC` validée : session, mémoire dense de 256 cellules et budget non nul.
#[derive(Debug)]
pub(crate) struct ValidExec {
    pub(crate) session: String,
    pub(crate) mem: [i64; MEM_SIZE],
    pub(crate) budget: NonZeroU16,
}

/// Valide `EXEC` : session, `mem` (256 valeurs), `budget` (`1..=65535`), dans cet ordre.
pub(crate) fn validate_exec(exec: Exec) -> Result<ValidExec, ProtocolError> {
    let Exec {
        session,
        mem,
        budget,
    } = exec;
    validate_session(&session)?;
    if mem.len() != MEM_SIZE {
        return Err(ProtocolError::new(
            ErrorCode::BadMemory,
            format!("mem : {} valeurs au lieu de {MEM_SIZE}", mem.len()),
        ));
    }
    let mem: [i64; MEM_SIZE] = mem.try_into().map_err(|_| {
        ProtocolError::new(
            ErrorCode::BadMemory,
            "mem : conversion en 256 cellules impossible",
        )
    })?;
    let budget = u16::try_from(budget)
        .ok()
        .and_then(NonZeroU16::new)
        .ok_or_else(|| {
            ProtocolError::new(
                ErrorCode::BadBudget,
                format!("budget hors de 1..=65535 : {budget}"),
            )
        })?;
    Ok(ValidExec {
        session,
        mem,
        budget,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn error_codes_have_the_exact_k8_strings_and_close_policy() {
        let all = [
            (ErrorCode::BadFrame, "bad_frame", true),
            (ErrorCode::BadProto, "bad_proto", true),
            (ErrorCode::BadProgram, "bad_program", true),
            (ErrorCode::TooManySessions, "too_many_sessions", false),
            (ErrorCode::NoSuchSession, "no_such_session", false),
            (ErrorCode::BadMemory, "bad_memory", true),
            (ErrorCode::BadBudget, "bad_budget", true),
            (ErrorCode::UnexpectedMessage, "unexpected_message", true),
        ];
        for (code, text, closes) in all {
            assert_eq!(code.as_str(), text);
            assert_eq!(code.closes(), closes, "{text}");
        }
    }

    #[test]
    fn session_identifiers_respect_k4() {
        assert!(validate_session("1").is_ok());
        assert!(validate_session("abc_DEF-09").is_ok());
        assert!(validate_session(&"a".repeat(64)).is_ok());
        let long = "a".repeat(65);
        for bad in ["", long.as_str(), "a b", "a/b", "é"] {
            let err = validate_session(bad).unwrap_err();
            assert_eq!(err.code, ErrorCode::BadFrame, "{bad:?}");
        }
    }

    #[test]
    fn open_requires_proto_one() {
        assert!(validate_open(Open { proto: 1 }).is_ok());
        let err = validate_open(Open { proto: 2 }).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadProto);
    }

    #[test]
    fn exec_requires_exactly_256_memory_cells() {
        let ok = Exec {
            session: "1".to_string(),
            mem: vec![0; MEM_SIZE],
            budget: 1,
        };
        let valid = validate_exec(ok).unwrap();
        assert_eq!(valid.budget.get(), 1);
        assert_eq!(valid.mem.len(), MEM_SIZE);
        for len in [0, 255, 257] {
            let exec = Exec {
                session: "1".to_string(),
                mem: vec![0; len],
                budget: 1,
            };
            assert_eq!(validate_exec(exec).unwrap_err().code, ErrorCode::BadMemory);
        }
    }

    #[test]
    fn exec_budget_is_one_to_65535() {
        for budget in [1, 1000, 65535] {
            let exec = Exec {
                session: "1".to_string(),
                mem: vec![0; MEM_SIZE],
                budget,
            };
            assert_eq!(i64::from(validate_exec(exec).unwrap().budget.get()), budget);
        }
        for budget in [-1, 0, 65536] {
            let exec = Exec {
                session: "1".to_string(),
                mem: vec![0; MEM_SIZE],
                budget,
            };
            assert_eq!(validate_exec(exec).unwrap_err().code, ErrorCode::BadBudget);
        }
    }

    #[test]
    fn sensed_carries_value_xor_fault_and_never_bad_header() {
        assert_eq!(parse_sensed(br#"{"value": -3}"#).unwrap(), Ok(-3));
        assert_eq!(
            parse_sensed(br#"{"fault":"BadSensor"}"#).unwrap(),
            Err(Fault::BadSensor)
        );
        for bad in [
            &br#"{"value":1,"fault":"BadSensor"}"#[..],
            &br#"{}"#[..],
            &br#"{"fault":"BadHeader"}"#[..],
            &br#"{"fault":"Boom"}"#[..],
            &br#"not json"#[..],
        ] {
            assert_eq!(parse_sensed(bad).unwrap_err().code, ErrorCode::BadFrame);
        }
    }

    #[test]
    fn ready_serializes_the_k3_fields() {
        let ready = Ready {
            proto: PROTO_VERSION,
            spec: SPEC_NAME,
            spec_version: "1.9.0",
            sessions_max: SESSIONS_MAX,
        };
        let value = serde_json::to_value(&ready).unwrap();
        assert_eq!(value["proto"].as_u64(), Some(1));
        assert_eq!(value["spec"].as_str(), Some("PBC1"));
        assert_eq!(value["spec_version"].as_str(), Some("1.9.0"));
        assert_eq!(value["sessions_max"].as_u64(), Some(16));
    }

    #[test]
    fn action_names_match_e4() {
        assert_eq!(action_name(0), Some("MOVE"));
        assert_eq!(action_name(1), Some("TAKE"));
        assert_eq!(action_name(2), Some("DROP"));
        assert_eq!(action_name(3), Some("EAT"));
        assert_eq!(action_name(4), None);
    }
}
