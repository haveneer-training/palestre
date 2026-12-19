//! Cadrage des trames — annexe K.2.
//!
//! Une trame est `type` (1 octet, `0x11..=0x1D`), `len` (`u32` gros-boutiste) et `payload`.
//! Les bornes de `len` sont vérifiées avant toute allocation (K.2) : une trame qui annonce
//! plus que la borne de son sens est refusée sans lire ni réserver sa charge utile.

use std::io::{self, Read, Write};

use thiserror::Error;

/// Borne normative client → serveur : taille maximale d'un `.pbc` (K.2, A.1).
pub(crate) const MAX_CLIENT_FRAME_LEN: usize = 98_307;
/// Borne normative serveur → client : `RESULT` au plus `256 + 65535` entiers (K.2).
pub(crate) const MAX_SERVER_FRAME_LEN: usize = 4_194_304;

/// Les treize types de trame de K.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameType {
    /// `0x11` — `OPEN`, ouverture de protocole (client → serveur).
    Open,
    /// `0x12` — `READY`, réponse du serveur à `OPEN`.
    Ready,
    /// `0x13` — `SUBMIT`, octets bruts d'un fichier `.pbc`.
    Submit,
    /// `0x14` — `SESSION`, session créée pour un programme.
    Session,
    /// `0x15` — `EXEC`, demande d'exécution.
    Exec,
    /// `0x16` — `SENSE`, rappel de capteur (serveur → client).
    Sense,
    /// `0x17` — `SENSED`, réponse à `SENSE`.
    Sensed,
    /// `0x18` — `ACT`, rappel d'action (serveur → client).
    Act,
    /// `0x19` — `ACTED`, réponse à `ACT`.
    Acted,
    /// `0x1A` — `RAND`, rappel de tirage (serveur → client).
    Rand,
    /// `0x1B` — `DREW`, réponse à `RAND`.
    Drew,
    /// `0x1C` — `RESULT`, résultat d'exécution.
    Result,
    /// `0x1D` — `ERROR`, erreur protocolaire.
    Error,
}

impl FrameType {
    /// L'octet de type sur le fil.
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Open => 0x11,
            Self::Ready => 0x12,
            Self::Submit => 0x13,
            Self::Session => 0x14,
            Self::Exec => 0x15,
            Self::Sense => 0x16,
            Self::Sensed => 0x17,
            Self::Act => 0x18,
            Self::Acted => 0x19,
            Self::Rand => 0x1A,
            Self::Drew => 0x1B,
            Self::Result => 0x1C,
            Self::Error => 0x1D,
        }
    }

    /// Le type correspondant à un octet, ou `BadType` hors de `0x11..=0x1D` (K.2).
    pub(crate) fn from_code(code: u8) -> Result<Self, FrameError> {
        match code {
            0x11 => Ok(Self::Open),
            0x12 => Ok(Self::Ready),
            0x13 => Ok(Self::Submit),
            0x14 => Ok(Self::Session),
            0x15 => Ok(Self::Exec),
            0x16 => Ok(Self::Sense),
            0x17 => Ok(Self::Sensed),
            0x18 => Ok(Self::Act),
            0x19 => Ok(Self::Acted),
            0x1A => Ok(Self::Rand),
            0x1B => Ok(Self::Drew),
            0x1C => Ok(Self::Result),
            0x1D => Ok(Self::Error),
            _ => Err(FrameError::BadType(code)),
        }
    }

    /// Nom lisible, pour les messages d'erreur.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Open => "OPEN",
            Self::Ready => "READY",
            Self::Submit => "SUBMIT",
            Self::Session => "SESSION",
            Self::Exec => "EXEC",
            Self::Sense => "SENSE",
            Self::Sensed => "SENSED",
            Self::Act => "ACT",
            Self::Acted => "ACTED",
            Self::Rand => "RAND",
            Self::Drew => "DREW",
            Self::Result => "RESULT",
            Self::Error => "ERROR",
        }
    }
}

/// Erreur de cadrage : E/S, ou violation protocolaire qui vaudra `bad_frame`.
#[derive(Debug, Error)]
pub(crate) enum FrameError {
    /// Erreur d'entrée/sortie du transport.
    #[error("E/S : {0}")]
    Io(#[from] io::Error),
    /// `type` hors de `0x11..=0x1D`.
    #[error("type de trame inconnu : {0:#04x}")]
    BadType(u8),
    /// `len` dépasse la borne du sens de la trame.
    #[error("longueur de trame hors bornes : {len} > {max}")]
    LengthOutOfBounds {
        /// Longueur annoncée par l'en-tête.
        len: u32,
        /// Borne applicable à ce sens.
        max: usize,
    },
    /// La connexion s'est terminée au milieu d'une trame.
    #[error("trame tronquée")]
    Truncated,
}

/// Lit une trame dans `buf` (sans allouer si sa capacité suffit) et rend son type.
///
/// `Ok(None)` signale une fin de flux propre, avant tout octet d'en-tête. `Truncated`
/// signale une coupure au milieu d'une trame : dans les deux cas la connexion se ferme
/// sans `ERROR` (K.8). `BadType` et `LengthOutOfBounds` sont les violations qui valent
/// `bad_frame` ; elles sont détectées avant toute lecture ou allocation du payload (K.2).
pub(crate) fn read_frame_into<R: Read>(
    reader: &mut R,
    max_len: usize,
    buf: &mut Vec<u8>,
) -> Result<Option<FrameType>, FrameError> {
    let mut first = [0u8; 1];
    match reader.read_exact(&mut first) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(FrameError::Io(err)),
    }
    let mut rest = [0u8; 4];
    if let Err(err) = reader.read_exact(&mut rest) {
        return if err.kind() == io::ErrorKind::UnexpectedEof {
            Err(FrameError::Truncated)
        } else {
            Err(FrameError::Io(err))
        };
    }
    let [code] = first;
    let [b0, b1, b2, b3] = rest;
    let kind = FrameType::from_code(code)?;
    let len = u32::from_be_bytes([b0, b1, b2, b3]);
    let len_usize =
        usize::try_from(len).map_err(|_| FrameError::LengthOutOfBounds { len, max: max_len })?;
    if len_usize > max_len {
        return Err(FrameError::LengthOutOfBounds { len, max: max_len });
    }
    buf.clear();
    buf.resize(len_usize, 0);
    if let Err(err) = reader.read_exact(buf.as_mut_slice()) {
        return if err.kind() == io::ErrorKind::UnexpectedEof {
            Err(FrameError::Truncated)
        } else {
            Err(FrameError::Io(err))
        };
    }
    Ok(Some(kind))
}

/// Écrit une trame ; la charge utile ne doit pas dépasser la borne serveur → client (K.2).
pub(crate) fn write_frame<W: Write>(
    writer: &mut W,
    kind: FrameType,
    payload: &[u8],
) -> Result<(), FrameError> {
    let len = u32::try_from(payload.len()).map_err(|_| FrameError::LengthOutOfBounds {
        len: u32::MAX,
        max: MAX_SERVER_FRAME_LEN,
    })?;
    if payload.len() > MAX_SERVER_FRAME_LEN {
        return Err(FrameError::LengthOutOfBounds {
            len,
            max: MAX_SERVER_FRAME_LEN,
        });
    }
    writer.write_all(&[kind.code()]).map_err(FrameError::Io)?;
    writer
        .write_all(&len.to_be_bytes())
        .map_err(FrameError::Io)?;
    writer.write_all(payload).map_err(FrameError::Io)?;
    writer.flush().map_err(FrameError::Io)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const ALL: [FrameType; 13] = [
        FrameType::Open,
        FrameType::Ready,
        FrameType::Submit,
        FrameType::Session,
        FrameType::Exec,
        FrameType::Sense,
        FrameType::Sensed,
        FrameType::Act,
        FrameType::Acted,
        FrameType::Rand,
        FrameType::Drew,
        FrameType::Result,
        FrameType::Error,
    ];

    fn read_one(bytes: &[u8]) -> Result<Option<(FrameType, Vec<u8>)>, FrameError> {
        let mut cursor = Cursor::new(bytes);
        let mut buf = Vec::new();
        let kind = read_frame_into(&mut cursor, MAX_CLIENT_FRAME_LEN, &mut buf)?;
        Ok(kind.map(|kind| (kind, buf)))
    }

    #[test]
    fn every_type_round_trips_with_big_endian_length() {
        assert_eq!(ALL.len(), 13);
        for kind in ALL {
            let mut out = Vec::new();
            write_frame(&mut out, kind, b"abc").unwrap();
            assert_eq!(out[0], kind.code());
            assert_eq!(&out[1..5], &3u32.to_be_bytes());
            assert_eq!(read_one(&out).unwrap(), Some((kind, b"abc".to_vec())));
        }
    }

    #[test]
    fn clean_eof_is_not_an_error() {
        assert!(matches!(read_one(&[]), Ok(None)));
    }

    #[test]
    fn unknown_type_is_bad_frame() {
        assert!(matches!(
            read_one(&[0x10, 0, 0, 0, 0]),
            Err(FrameError::BadType(0x10))
        ));
        assert!(matches!(
            read_one(&[0x1E, 0, 0, 0, 0]),
            Err(FrameError::BadType(0x1E))
        ));
    }

    #[test]
    fn length_over_bound_is_rejected_before_any_payload() {
        let mut bytes = Vec::new();
        bytes.push(FrameType::Submit.code());
        bytes.extend_from_slice(&(MAX_CLIENT_FRAME_LEN as u32 + 1).to_be_bytes());
        assert!(matches!(
            read_one(&bytes),
            Err(FrameError::LengthOutOfBounds { len, max })
                if len as usize == MAX_CLIENT_FRAME_LEN + 1 && max == MAX_CLIENT_FRAME_LEN
        ));
    }

    #[test]
    fn truncated_header_or_payload_is_truncated() {
        assert!(matches!(
            read_one(&[FrameType::Open.code(), 0, 0]),
            Err(FrameError::Truncated)
        ));
        let mut bytes = Vec::new();
        bytes.push(FrameType::Open.code());
        bytes.extend_from_slice(&4u32.to_be_bytes());
        bytes.extend_from_slice(b"ab");
        assert!(matches!(read_one(&bytes), Err(FrameError::Truncated)));
    }

    #[test]
    fn zero_length_payload_round_trips() {
        let mut out = Vec::new();
        write_frame(&mut out, FrameType::Rand, b"").unwrap();
        assert_eq!(read_one(&out).unwrap(), Some((FrameType::Rand, Vec::new())));
    }

    #[test]
    fn read_reuses_the_buffer_without_reallocating() {
        let mut out = Vec::new();
        write_frame(&mut out, FrameType::Open, b"{}").unwrap();
        let mut buf = Vec::with_capacity(MAX_CLIENT_FRAME_LEN);
        let capacity = buf.capacity();
        let mut cursor = Cursor::new(out);
        let kind = read_frame_into(&mut cursor, MAX_CLIENT_FRAME_LEN, &mut buf).unwrap();
        assert_eq!(kind, Some(FrameType::Open));
        assert_eq!(buf, b"{}");
        assert_eq!(buf.capacity(), capacity);
    }

    #[test]
    fn write_refuses_a_payload_over_the_server_bound() {
        let payload = vec![0u8; MAX_SERVER_FRAME_LEN + 1];
        let mut out = Vec::new();
        assert!(matches!(
            write_frame(&mut out, FrameType::Result, &payload),
            Err(FrameError::LengthOutOfBounds { .. })
        ));
        assert!(out.is_empty());
    }
}
