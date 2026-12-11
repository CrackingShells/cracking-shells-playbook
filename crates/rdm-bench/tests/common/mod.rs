//! What the bench's test crates (`cells.rs`, `seams.rs`) share.

/// Waits until process `pid` runs the binary `name`: the shell that planted it forked first and
/// the binary replaces it a moment later. Panics after ten seconds.
#[cfg(unix)]
pub fn wait_until_running_as(pid: u32, name: &str) {
    use std::process::Command;
    use std::time::{Duration, Instant};

    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let comm = Command::new("ps")
            .args(["-o", "comm=", "-p", &pid.to_string()])
            .output()
            .expect("ps runs");
        if String::from_utf8_lossy(&comm.stdout).trim().ends_with(name) {
            return;
        }
        assert!(
            Instant::now() < until,
            "process {pid} did not become {name} within 10 s"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
