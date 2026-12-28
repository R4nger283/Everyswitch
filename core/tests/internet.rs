//! What needs the internet: `cargo test -p everyswitch-core --test internet -- --ignored --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::Ipv4Addr;
use std::sync::atomic::AtomicBool;

use everyswitch_core::{installed, network};

#[test]
#[ignore = "needs the internet"]
fn ping() {
    let time = network::ping(Ipv4Addr::new(1, 1, 1, 1)).unwrap();
    println!("{time} ms");
    // An address nobody has.
    assert_eq!(network::ping(Ipv4Addr::new(192, 0, 2, 1)), None);
}

#[test]
#[ignore = "forgets the stored addresses, which Windows looks up again by itself"]
fn flush_dns() {
    network::flush_dns().unwrap();
}

#[test]
#[ignore = "asks winget, which takes a while"]
fn updates() {
    if !installed::has_winget() {
        println!("there is no winget here");
        return;
    }
    let updates = installed::find_updates(&AtomicBool::new(false)).unwrap();
    for u in &updates {
        println!("  {:<40} {} -> {}", u.id, u.current, u.available);
        assert!(!u.available.is_empty() && !u.id.contains(' ') && !u.name.is_empty());
    }
    println!("{} updates", updates.len());
}
