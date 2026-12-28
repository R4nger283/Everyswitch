//! The program without its window: as the helper with the rights of an administrator, and waiting for a timer.

#![allow(clippy::unwrap_used)]

use std::process::{Command, Stdio};
use std::time::Duration;

use everyswitch_core::error::INVALID;
use everyswitch_core::{Error, base64, elevation, power, time};

fn everyswitch(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_everyswitch"));
    command.args(arguments).stdin(Stdio::null());
    command
}

fn code(arguments: &[&str]) -> i32 {
    everyswitch(arguments).status().unwrap().code().unwrap()
}

#[test]
fn the_helper_answers_with_a_code_of_the_system() {
    // On Linux the error is a line of JSON, because the exit codes already mean something there.
    let answer = |payload: &str| {
        let output = everyswitch(&[elevation::FLAG, payload]).output().unwrap();
        let error: Option<Error> = serde_json::from_slice(&output.stdout).ok();
        error.map_or(output.status.code().unwrap(), |error| error.code)
    };
    let helper = |actions: &str| answer(&base64::encode(format!(r#"{{"language":"en","actions":{actions}}}"#).as_bytes()));
    #[cfg(windows)]
    {
        const NO_SUCH_SERVICE: i32 = 1060;
        assert_eq!(helper(r#"[{"type":"service","service":"NoSuchService","step":"start"}]"#), NO_SUCH_SERVICE);
    }
    assert_eq!(helper("[]"), INVALID);
    assert_eq!(helper(r#"[{"type":"runSomething","program":"cmd.exe"}]"#), INVALID);
    // Its own rights are enough for this one, so nobody needs the helper for it.
    assert_eq!(helper(r#"[{"type":"powerTimeout","display":true,"minutes":0}]"#), INVALID);
    assert_eq!(answer("not base64!"), INVALID);
}

#[test]
fn waits_for_its_time() {
    // It would lock the computer, but only an hour from now.
    let mut waiting = everyswitch(&[power::WAIT_FLAG, "lock", &(time::now_ms() + 3_600_000).to_string()]).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let ended = waiting.try_wait().unwrap();
    waiting.kill().unwrap();
    waiting.wait().unwrap();
    assert_eq!(ended, None);

    // The computer slept through the moment: nothing happens any more.
    assert_eq!(code(&[power::WAIT_FLAG, "lock", &(time::now_ms() - 3_600_000).to_string()]), 0);
    assert_eq!(code(&[power::WAIT_FLAG, "explode", "0"]), INVALID);
}
