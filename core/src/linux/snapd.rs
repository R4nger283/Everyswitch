//! Talks to snapd the way its own program does: HTTP over a socket.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::{Error, Result, error};

const SOCKET: &str = "/run/snapd.socket";

pub fn is_there() -> bool {
    Path::new(SOCKET).exists()
}

/// One question and its answer.
fn call(method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
    let mut socket = UnixStream::connect(SOCKET)?;
    // Somebody may have to type a password first.
    socket.set_read_timeout(Some(Duration::from_secs(150)))?;
    let body = body.map(Value::to_string).unwrap_or_default();
    // With 1.0 the answer ends when the connection does.
    let head = format!(
        "{method} {path} HTTP/1.0\r\nHost: localhost\r\nX-Allow-Interaction: true\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    socket.write_all((head + &body).as_bytes())?;
    let mut answer = Vec::new();
    socket.read_to_end(&mut answer)?;
    parse(&answer)
}

fn parse(answer: &[u8]) -> Result<Value> {
    let start = answer.windows(4).position(|four| four == b"\r\n\r\n").ok_or_else(Error::unknown)? + 4;
    let answer: Value = serde_json::from_slice(&answer[start..])?;
    if answer["type"] != "error" {
        return Ok(answer);
    }
    if matches!(answer["status-code"].as_i64(), Some(401 | 403)) || answer["result"]["kind"] == "auth-cancelled" {
        return Err(Error::system(error::DENIED));
    }
    Err(Error::new(answer["result"]["message"].as_str().unwrap_or_default()))
}

pub fn get(path: &str) -> Result<Vec<Value>> {
    match call("GET", path, None)?["result"].take() {
        Value::Array(list) => Ok(list),
        _ => Ok(Vec::new()),
    }
}

/// Has snapd do something with a snap and waits until it is done.
pub fn act(snap: &str, action: &str) -> Result<()> {
    if snap.is_empty() || !snap.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') {
        return Err(Error::system(error::INVALID));
    }
    let answer = call("POST", &format!("/v2/snaps/{snap}"), Some(&serde_json::json!({ "action": action })))?;
    let change = answer["change"].as_str().ok_or_else(Error::unknown)?.to_owned();
    loop {
        let state = call("GET", &format!("/v2/changes/{change}"), None)?;
        if state["result"]["ready"] == true {
            return match state["result"]["err"].as_str() {
                Some(error) => Err(Error::new(error.lines().last().unwrap_or(error).trim())),
                None => Ok(()),
            };
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let ok = b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"type\":\"sync\",\"result\":[{\"name\":\"firefox\"}]}";
        assert_eq!(parse(ok).unwrap()["result"][0]["name"], "firefox");
        let refused = b"HTTP/1.0 403 Forbidden\r\n\r\n{\"type\":\"error\",\"status-code\":403,\"result\":{\"message\":\"access denied\"}}";
        assert_eq!(parse(refused).unwrap_err().code, error::DENIED);
        assert!(parse(b"nothing").is_err());
        assert!(act("../x", "remove").is_err());
    }
}
