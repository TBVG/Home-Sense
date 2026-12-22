// SPDX-License-Identifier: AGPL-3.0-or-later
//! Runs the real home-sensor program and checks that another linked device receives its status, over the local
//! network, encrypted with the shared pairing code.

use link::{Key, Msg, Node};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn sensor_program_reaches_another_device() {
    let key = Key::generate();
    let (sensor_port, app_port) = (47561u16, 47562u16);
    // the "main app" side: listens, and knows where the sensor is
    let app = Node::start(key.clone(), app_port, &[format!("127.0.0.1:{sensor_port}")]).expect("app node starts");
    let mut child = Command::new(env!("CARGO_BIN_EXE_home-sensor"))
        .args(["--code", &key.to_code(), "--name", "TestSensor", "--port", &sensor_port.to_string(), "--peer", &format!("127.0.0.1:{app_port}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("sensor program starts");
    let started = Instant::now();
    let mut heard = None;
    while started.elapsed() < Duration::from_secs(12) && heard.is_none() {
        while let Some(r) = app.try_recv() {
            if let Msg::Status(s) = r.msg {
                heard = Some(s);
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    let _ = child.wait();
    let s = heard.expect("the sensor's status should arrive within 12 seconds");
    assert_eq!(s.name, "TestSensor");
    assert_eq!(s.sound, 0, "a sensor has no microphone");
}

#[test]
fn sensor_program_refuses_a_wrong_code() {
    let out = Command::new(env!("CARGO_BIN_EXE_home-sensor")).args(["--code", "not-a-code"]).output().expect("runs");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not right"));
}
