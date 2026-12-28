//! The program without its window: as the helper with the rights of an administrator, and waiting for a timer.

#![allow(clippy::unwrap_used)]

use std::process::{Command, Stdio};
use std::time::Duration;

use everyswitch_core::{base64, elevation, power, win};

fn everyswitch(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_everyswitch"));
    command.args(arguments).stdin(Stdio::null());
    command
}

fn code(arguments: &[&str]) -> i32 {
    everyswitch(arguments).status().unwrap().code().unwrap()
}

#[test]
fn the_helper_answers_with_a_code_of_windows() {
    let helper = |actions: &str| code(&[elevation::FLAG, &base64::encode(actions.as_bytes())]);
    const NO_SUCH_SERVICE: i32 = 1060;
    const INVALID: i32 = 87;
    assert_eq!(helper(r#"[{"type":"service","service":"NoSuchService","step":"start"}]"#), NO_SUCH_SERVICE);
    assert_eq!(helper("[]"), INVALID);
    assert_eq!(helper(r#"[{"type":"runSomething","program":"cmd.exe"}]"#), INVALID);
    // Its own rights are enough for this one, so nobody needs the helper for it.
    assert_eq!(helper(r#"[{"type":"powerTimeout","display":true,"minutes":0}]"#), INVALID);
    assert_eq!(code(&[elevation::FLAG, "not base64!"]), INVALID);
}

#[test]
fn waits_for_its_time() {
    // It would lock the computer, but only an hour from now.
    let mut waiting = everyswitch(&[power::WAIT_FLAG, "lock", &(win::now_ms() + 3_600_000).to_string()]).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let ended = waiting.try_wait().unwrap();
    waiting.kill().unwrap();
    waiting.wait().unwrap();
    assert_eq!(ended, None);

    // The computer slept through the moment: nothing happens any more.
    assert_eq!(code(&[power::WAIT_FLAG, "lock", &(win::now_ms() - 3_600_000).to_string()]), 0);
    assert_eq!(code(&[power::WAIT_FLAG, "explode", "0"]), 87);
}
