//! Prints the Sandbox check text (Settings > Plugins > Advanced) for a real
//! start of the helper on a data folder of the tester's choosing, without
//! building or opening the app: the same `spawn::start` a session calls (the
//! cache's Low label, the start-up self-test, the AppContainer launch), the
//! hello, the helper's `Ready`, and the same text the page shows.
//!
//! Windows only, and ignored unless asked for, since it starts the helper on a
//! folder outside the test's own:
//!
//! ```text
//! set YAPFAST_PLUGINS=C:\yf-target\fast\yapfast-plugins.exe
//! set YAPFAST_TEST_DATA_DIR=C:\yapfast-test
//! cargo test --locked --profile fast -p yapfast-plugins --test sandbox_check_text -- --ignored --nocapture
//! ```

#![cfg(windows)]

use std::path::PathBuf;

use yapfast_plugin_api::API_VERSION;
use yapfast_plugin_api::frame::{Frame, FrameKind, read_frame, write_frame};
use yapfast_plugin_api::message::{FromHelper, ToHelper};
use yapfast_plugins::bridge::sandbox_check_text;
use yapfast_plugins::spawn::{self, Stderr};

#[test]
#[ignore = "starts the real helper on the folder YAPFAST_TEST_DATA_DIR names"]
fn print_the_sandbox_check_text() {
    let data_dir = PathBuf::from(
        std::env::var_os("YAPFAST_TEST_DATA_DIR")
            .filter(|path| !path.is_empty())
            .expect("set YAPFAST_TEST_DATA_DIR to the test data folder"),
    );
    assert!(
        std::env::var_os("YAPFAST_PLUGINS").is_some(),
        "YAPFAST_PLUGINS must name the built yapfast-plugins.exe"
    );
    std::fs::create_dir_all(&data_dir).expect("the data folder");
    let started = std::time::Instant::now();
    let mut helper = spawn::start(&data_dir, Stderr::Inherit, 2 << 30).expect("the helper starts");
    let hello = serde_json::to_vec(&ToHelper::Hello { api: API_VERSION }).expect("a hello");
    write_frame(&mut helper.stdin, &Frame::new(FrameKind::Hello, 0, hello)).expect("sent");
    let frame = read_frame(&mut helper.stdout)
        .expect("read")
        .expect("the helper's Ready");
    let elapsed = started.elapsed();
    let ready: FromHelper = serde_json::from_slice(&frame.payload).expect("a message");
    let FromHelper::Ready {
        version, sandbox, ..
    } = ready
    else {
        panic!("the helper's first message wasn't a Ready");
    };
    println!("===== Sandbox check: {} =====", data_dir.display());
    println!("{}", sandbox_check_text(&version, &sandbox));
    println!(
        "===== end ({} ms from start to Ready) =====",
        elapsed.as_millis()
    );
    drop(helper.stdin);
    let _ = helper.child.kill();
    let _ = helper.child.wait();
}
