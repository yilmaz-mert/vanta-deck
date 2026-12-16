//! What is said over the pipe `\\.\pipe\vanta-deck-hw`: one line of JSON per
//! request, one per answer. Used by both ends.
//!
//! Every answer that is not an error carries the whole status, so one request
//! a second is all the telemetry there is; none of it is written to the disk.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::engine::EngineStatus;
use crate::engine::calibration::Calibration;
use crate::error::{HwError, HwResult, ReportedError};
use crate::model::{DriverStatus, FanId, Readings};

pub const PIPE_NAME: &str = r"\\.\pipe\vanta-deck-hw";
pub const SERVICE_NAME: &str = "VantaDeckHw";
/// What a client opens the pipe with: read and write, but not "create another
/// end", which `GENERIC_WRITE` would include and which it has no right to.
pub const PIPE_CLIENT_ACCESS: u32 = 0x0012_019B;
/// Without the line break.
pub const MAX_REQUEST_BYTES: usize = 16 * 1024;
/// Generous: a status is a few KB.
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    SetProfile {
        profile: String,
    },
    /// `duty: null` gives the fan back to the profile.
    SetFanOverride {
        fan: FanId,
        duty: Option<u8>,
    },
    IdentifyFan {
        fan: FanId,
    },
    /// An empty list ends a running calibration.
    Calibrate {
        fans: Vec<FanId>,
    },
    /// 0 ends it.
    Boost {
        seconds: u32,
    },
    PauseBios {
        paused: bool,
    },
    ReloadConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Response {
    Status { status: Box<Snapshot> },
    Error { error: ReportedError },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    /// The service's, to notice one that is older than the app.
    pub version: String,
    pub profile: String,
    pub readings: Readings,
    pub engine: EngineStatus,
    pub driver: DriverStatus,
    pub calibrations: BTreeMap<FanId, Calibration>,
    /// Why fans are the BIOS's although the profile says otherwise.
    pub control_error: Option<ReportedError>,
}

/// Who may use the pipe: the system, administrators and the one user the
/// service was installed for.
pub fn pipe_sddl(user: Option<&str>) -> HwResult<String> {
    let user = match user {
        Some(sid) if is_user_sid(sid) => format!("(A;;{PIPE_CLIENT_ACCESS:#x};;;{sid})"),
        Some(sid) => return Err(HwError::BadRequest(format!("geçersiz SID: {sid}"))),
        None => String::new(),
    };
    Ok(format!("D:P(A;;GA;;;SY)(A;;GA;;;BA){user}"))
}

/// A local, domain (`S-1-5-21-…`) or Entra ID (`S-1-12-1-…`) account: never a
/// group like "everyone", and nothing that could end the text it is put into.
pub fn is_user_sid(sid: &str) -> bool {
    let rest = sid.strip_prefix("S-1-5-21-").or_else(|| sid.strip_prefix("S-1-12-1-"));
    let part = |part: &str| !part.is_empty() && part.len() <= 10 && part.bytes().all(|b| b.is_ascii_digit());
    rest.is_some_and(|rest| rest.split('-').count() == 4 && rest.split('-').all(part))
}

impl Request {
    pub fn parse(line: &[u8]) -> HwResult<Self> {
        if line.len() > MAX_REQUEST_BYTES {
            return Err(HwError::BadRequest("satır çok uzun".into()));
        }
        serde_json::from_slice(line).map_err(|err| HwError::BadRequest(err.to_string()))
    }
}

impl Response {
    pub fn parse(line: &[u8]) -> HwResult<Self> {
        serde_json::from_slice(line).map_err(|err| HwError::BadRequest(err.to_string()))
    }

    pub fn into_result(self) -> Result<Snapshot, ReportedError> {
        match self {
            Self::Status { status } => Ok(*status),
            Self::Error { error } => Err(error),
        }
    }
}

/// One line, with its line break. JSON never contains a raw one itself.
pub fn to_line(value: &impl Serialize) -> HwResult<Vec<u8>> {
    let mut line = serde_json::to_vec(value).map_err(|err| HwError::BadRequest(err.to_string()))?;
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CpuReading, FanReading};

    #[test]
    fn the_requests_are_what_the_protocol_says() -> HwResult<()> {
        for (line, request) in [
            (r#"{"cmd":"status"}"#, Request::Status),
            (r#"{"cmd":"set_profile","profile":"silent"}"#, Request::SetProfile { profile: "silent".into() }),
            (r#"{"cmd":"set_fan_override","fan":"a/1","duty":60}"#, Request::SetFanOverride { fan: "a/1".into(), duty: Some(60) }),
            (r#"{"cmd":"set_fan_override","fan":"a/1","duty":null}"#, Request::SetFanOverride { fan: "a/1".into(), duty: None }),
            (r#"{"cmd":"identify_fan","fan":"a/1"}"#, Request::IdentifyFan { fan: "a/1".into() }),
            (r#"{"cmd":"calibrate","fans":["a/1"]}"#, Request::Calibrate { fans: vec!["a/1".into()] }),
            (r#"{"cmd":"boost","seconds":60}"#, Request::Boost { seconds: 60 }),
            (r#"{"cmd":"pause_bios","paused":true}"#, Request::PauseBios { paused: true }),
            (r#"{"cmd":"reload_config"}"#, Request::ReloadConfig),
        ] {
            assert_eq!(Request::parse(line.as_bytes())?, request);
            assert_eq!(to_line(&request)?, format!("{line}\n").into_bytes());
        }
        Ok(())
    }

    #[test]
    fn the_pipe_is_for_one_user_and_never_for_a_group() {
        let sid = "S-1-5-21-1111111111-222222222-3333333333-1001";
        let sddl = pipe_sddl(Some(sid));
        assert_eq!(sddl.ok().as_deref(), Some("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12019b;;;S-1-5-21-1111111111-222222222-3333333333-1001)"));
        assert_eq!(pipe_sddl(None).ok().as_deref(), Some("D:P(A;;GA;;;SY)(A;;GA;;;BA)"));
        assert!(is_user_sid("S-1-12-1-1234567890-1234567890-1234567890-1234567890"));
        for bad in ["", "WD", "S-1-1-0", "S-1-5-32-545", "S-1-5-21-1-2-3", "S-1-5-21-1-2-3-4)(A;;GA;;;WD", "S-1-5-21-1-2-3-4-5", "S-1-5-21-1--3-4"] {
            assert!(pipe_sddl(Some(bad)).is_err(), "{bad}");
        }
        assert_eq!(PIPE_CLIENT_ACCESS & 0x4, 0, "FILE_CREATE_PIPE_INSTANCE");
    }

    #[test]
    fn anything_else_is_refused() {
        for line in [
            "",
            "status",
            r#"{"cmd":"write_register","port":46}"#,
            r#"{"cmd":"boost"}"#,
            r#"{"cmd":"boost","seconds":-1}"#,
            r#"{"cmd":"set_profile","profile":"silent","config":"C:\\x"}"#,
            r#"{"cmd":"set_fan_override","fan":"a/1","duty":300}"#,
        ] {
            assert!(matches!(Request::parse(line.as_bytes()), Err(HwError::BadRequest(_))), "{line}");
        }
        assert!(Request::parse(&vec![b' '; MAX_REQUEST_BYTES + 1]).is_err());
    }

    #[test]
    fn a_status_and_an_error_survive_the_way() -> HwResult<()> {
        let snapshot = Snapshot {
            version: "0.1.0".into(),
            profile: "gaming".into(),
            readings: Readings {
                cpu: CpuReading { name: "satır\nsonu".into(), temp_c: Some(61.5), ..CpuReading::default() },
                fans: vec![FanReading { id: "a/0".into(), rpm: None, ..FanReading::default() }],
                ..Readings::default()
            },
            ..Snapshot::default()
        };
        let line = to_line(&Response::Status { status: Box::new(snapshot.clone()) })?;
        assert_eq!(line.iter().filter(|b| **b == b'\n').count(), 1, "one line");
        assert_eq!(Response::parse(&line)?.into_result(), Ok(snapshot));

        let line = to_line(&Response::Error { error: HwError::Busy.report() })?;
        assert_eq!(Response::parse(&line)?.into_result().map_err(|e| e.code), Err("hardware.busy".into()));
        // A newer service may say more than this app knows.
        let newer = br#"{"status":{"version":"9.0","profile":"silent","future":1,"readings":{"cpu":{"name":"x","cores":8}}}}"#;
        assert_eq!(Response::parse(newer)?.into_result().map(|s| s.version), Ok("9.0".into()));
        Ok(())
    }
}
