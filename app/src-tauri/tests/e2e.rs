//! End-to-end tests of the real app window (WebDriver via tauri-driver and WebKitWebDriver), on a virtual display
//! (Xvfb) with its own D-Bus session, so nothing appears on the user's screen and a running Dienstwerk is not
//! touched. Needs a build with the embedded frontend:
//!
//! ```text
//! (cd app && npm run build) && DIENSTWERK_E2E=1 cargo test -p dienstwerk-app --features custom-protocol --test e2e
//! ```
//!
//! Screenshots land in `app/e2e/screenshots/` (not committed).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::doc_markdown)] // test code

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};

fn enabled() -> bool {
    if std::env::var("DIENSTWERK_E2E").as_deref() == Ok("1") {
        return true;
    }
    eprintln!("skipped (set DIENSTWERK_E2E=1; see the module documentation)");
    false
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn app_binary() -> PathBuf {
    #[cfg(not(feature = "custom-protocol"))]
    panic!("run with --features custom-protocol (the app must embed the built frontend)");
    #[cfg(feature = "custom-protocol")]
    PathBuf::from(env!("CARGO_BIN_EXE_dienstwerk-app"))
}

fn cli_binary() -> PathBuf {
    let path = repo().join("target/debug/dienstwerk");
    if !path.exists() {
        let status = Command::new("cargo")
            .args(["build", "-q", "-p", "dienstwerk-cli"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// An isolated user: own configuration, state, data folder and XDG folders (log file).
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Home {
        Home {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn apply(&self, cmd: &mut Command) {
        let p = self.path();
        cmd.env("DIENSTWERK_CONFIG_DIR", p.join("config"))
            .env("DIENSTWERK_STATE_DIR", p.join("state"))
            .env("XDG_DATA_HOME", p.join("xdg-data"))
            .env("XDG_CONFIG_HOME", p.join("xdg-config"))
            .env("XDG_CACHE_HOME", p.join("xdg-cache"))
            .env("GDK_BACKEND", "x11")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .current_dir(p);
    }

    /// Run the command line in this home (to prepare data); returns stdout.
    fn cli(&self, args: &[&str]) -> String {
        let mut cmd = Command::new(cli_binary());
        self.apply(&mut cmd);
        let out = cmd.args(args).output().unwrap();
        assert!(
            out.status.success(),
            "dienstwerk {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Home {
    /// The app's log file.
    fn log(&self) -> String {
        std::fs::read_to_string(self.path().join("xdg-data/at.dienstwerk.app/logs/dienstwerk.log")).unwrap_or_default()
    }

    /// Like [`Home::cli`], but fails if the command doesn't finish in time (e.g. waiting for a lock).
    fn cli_within(&self, args: &[&str], limit: Duration) -> String {
        let mut cmd = Command::new(cli_binary());
        self.apply(&mut cmd);
        let out_file = self.path().join("cli-out.txt");
        let mut child = cmd
            .args(args)
            .stdout(std::fs::File::create(&out_file).unwrap())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + limit;
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success(), "dienstwerk {args:?} failed");
                return std::fs::read_to_string(&out_file).unwrap();
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                panic!("dienstwerk {args:?} did not finish – is the data set still locked by the app?");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// HTTP client with a time limit, so a stuck window fails the test instead of hanging it.
fn http() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .new_agent()
}

/// tauri-driver on its own virtual display and D-Bus session; stopped (whole process group) on drop.
struct Driver {
    child: Child,
    port: u16,
}

impl Driver {
    fn start(home: &Home, port: u16) -> Driver {
        assert!(
            http().get(&format!("http://127.0.0.1:{port}/status")).call().is_err(),
            "port {port} is taken – a tauri-driver of an aborted run is still running"
        );
        let mut cmd = Command::new("dbus-run-session");
        // own display number per test: `xvfb-run -a` races when several tests start at once
        let display = (port / 10).to_string();
        cmd.args([
            "--",
            "xvfb-run",
            "-n",
            &display,
            "-s",
            "-screen 0 1280x900x24",
            "tauri-driver",
        ])
        .args(["--port", &port.to_string(), "--native-port", &(port + 1).to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        home.apply(&mut cmd);
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let child = cmd
            .spawn()
            .expect("dbus-run-session, xvfb-run and tauri-driver are needed");
        let driver = Driver { child, port };
        let deadline = Instant::now() + Duration::from_secs(20);
        while http().get(&driver.url("/status")).call().is_err() {
            assert!(Instant::now() < deadline, "tauri-driver did not start");
            std::thread::sleep(Duration::from_millis(200));
        }
        driver
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn session(&self) -> Session<'_> {
        let body = json!({"capabilities": {"alwaysMatch": {
            "tauri:options": {"application": app_binary().to_string_lossy()}}}});
        let response: Value = http()
            .post(&self.url("/session"))
            .send_json(&body)
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap();
        let id = response["value"]["sessionId"].as_str().expect("no session").to_owned();
        Session { driver: self, id }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = Command::new("kill")
            .args(["-TERM", "--", &format!("-{}", self.child.id())])
            .status();
        let _ = self.child.wait();
    }
}

/// One WebDriver session = one app window.
struct Session<'a> {
    driver: &'a Driver,
    id: String,
}

impl Session<'_> {
    fn url(&self, path: &str) -> String {
        self.driver.url(&format!("/session/{}{path}", self.id))
    }

    fn get(&self, path: &str) -> Value {
        http()
            .get(&self.url(path))
            .call()
            .unwrap()
            .body_mut()
            .read_json::<Value>()
            .unwrap()["value"]
            .clone()
    }

    fn post(&self, path: &str, body: &Value) -> Option<Value> {
        let mut response = http().post(&self.url(path)).send_json(body).ok()?;
        let ok = response.status().is_success();
        let value: Value = response.body_mut().read_json().ok()?;
        ok.then(|| value["value"].clone())
    }

    /// Wait for an element (CSS selector) and return its text.
    fn text(&self, selector: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(found) = self.post("/element", &json!({"using": "css selector", "value": selector})) {
                let element = found
                    .as_object()
                    .and_then(|o| o.values().next())
                    .and_then(Value::as_str)
                    .unwrap();
                return self
                    .get(&format!("/element/{element}/text"))
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
            }
            if Instant::now() >= deadline {
                self.screenshot("failure");
                let source = self.get("/source");
                panic!(
                    "element {selector} not found; page:\n{}",
                    source.as_str().unwrap_or_default()
                );
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn screenshot(&self, name: &str) {
        let data = self.get("/screenshot");
        let png = base64::engine::general_purpose::STANDARD
            .decode(data.as_str().unwrap())
            .unwrap();
        let dir = repo().join("app/e2e/screenshots");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.png")), png).unwrap();
    }

    /// Close the window like the user does – through the window itself, so the app gets its close event,
    /// publishes and exits (WebDriver's own "close window" bypasses that event).
    fn close_window(self) {
        let script = "window.__TAURI_INTERNALS__.invoke('plugin:window|close', { label: 'main' }); return true;";
        let _ = self.post("/execute/sync", &json!({"script": script, "args": []}));
        std::thread::sleep(Duration::from_millis(500));
        let _ = http().delete(&self.url("")).call();
    }
}

#[test]
fn first_start_without_data_set() {
    if !enabled() {
        return;
    }
    let home = Home::new();
    let driver = Driver::start(&home, 4500);
    let window = driver.session();
    assert!(
        window
            .text("[data-testid=not-configured]")
            .contains("noch kein Datenbestand")
    );
    assert!(window.text("footer").starts_with("Dienstwerk 2.0"));
    window.screenshot("c1-not-configured");
    // an unexpected failure is shown in the window, not swallowed
    let script = "window.__TAURI_INTERNALS__.invoke('gibt_es_nicht'); return true;";
    window.post("/execute/sync", &json!({"script": script, "args": []}));
    assert!(window.text(".banner-error").contains("gibt_es_nicht"));
    window.close_window();
}

#[test]
fn opens_the_data_set_and_publishes_on_close() {
    if !enabled() {
        return;
    }
    let home = Home::new();
    home.cli(&["init", "Daten", "--new", "--device-name", "Testgerät"]);
    let templates = repo().join("csv-templates");
    home.cli(&[
        "import",
        templates.join("services.csv").to_str().unwrap(),
        "--venues",
        templates.join("venues.csv").to_str().unwrap(),
    ]);
    // The data folder is unreachable when the app starts (e.g. a USB disk or network share): changes stay
    // local and pending; it comes back while the window is open; closing the window publishes them.
    let state_file = home.path().join("state/state.json");
    let mut state: Value = serde_json::from_str(&std::fs::read_to_string(&state_file).unwrap()).unwrap();
    state["dirty"] = json!(true);
    std::fs::write(&state_file, state.to_string()).unwrap();
    let (data, away) = (home.path().join("Daten"), home.path().join("Daten-weg"));
    std::fs::rename(&data, &away).unwrap();

    let driver = Driver::start(&home, 4510);
    let window = driver.session();
    assert_eq!(
        window.text("[data-testid=welcome] p"),
        "Datenbestand geöffnet: 1 Dienste."
    );
    assert!(window.text("footer").contains("Gerät: Testgerät"));
    assert!(window.text(".banner-warning").contains("nicht erreichbar"));
    assert!(
        window.text("main").matches("nicht erreichbar").count() == 1,
        "shown once"
    );
    window.screenshot("c1-offline");
    std::fs::rename(&away, &data).unwrap();
    window.close_window();

    // pending changes are published and the data set is released (the command line would wait for the lock)
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let state: Value = serde_json::from_str(&std::fs::read_to_string(&state_file).unwrap()).unwrap();
        if state["dirty"] == json!(false) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "pending changes were not published on close; log:\n{}",
            home.log()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        home.cli_within(&["status"], Duration::from_secs(10))
            .contains("Unveröffentlicht: nein")
    );
}

#[test]
fn a_second_start_only_focuses_the_running_window() {
    if !enabled() {
        return;
    }
    let home = Home::new();
    let app = app_binary();
    let app = app.to_str().unwrap();
    // first instance in the background, then a second one: it must hand over and end at once
    // wait until the first instance has started (its log line), then start the second one
    let log = home.path().join("xdg-data/at.dienstwerk.app/logs/dienstwerk.log");
    let log = log.display();
    let dir = home.path().display();
    let script = format!(
        "{app} 2>{dir}/first.err & first=$!; i=0; until grep -q startet {log} 2>/dev/null || [ $i -ge 300 ]; do sleep 0.1; i=$((i+1)); done; \
         sleep 1; start=$(date +%s); {app} 2>{dir}/second.err; second=$?; end=$(date +%s); \
         kill -0 $first && alive=yes || alive=no; kill $first; wait $first; \
         echo \"second=$second seconds=$((end - start)) first_alive=$alive\""
    );
    // The result goes to a file: D-Bus services started by the app inherit pipes and would keep them open.
    let result = home.path().join("single-instance.txt");
    let script = format!("{{ {script}; }} > {} 2>/dev/null", result.display());
    let mut cmd = Command::new("dbus-run-session");
    cmd.args(["--", "xvfb-run", "-n", "460", "sh", "-c", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    home.apply(&mut cmd);
    assert!(cmd.status().unwrap().success());
    let text = std::fs::read_to_string(&result).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("second="))
        .unwrap_or_else(|| panic!("{text}"));
    let errors = |name: &str| {
        let text = std::fs::read_to_string(home.path().join(name)).unwrap_or_default();
        text.lines()
            .filter(|l| l.contains("panic") || l.contains("rror"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(
        line.starts_with("second=0 "),
        "{line}\nfirst:\n{}\nsecond:\n{}",
        errors("first.err"),
        errors("second.err")
    );
    assert!(line.ends_with("first_alive=yes"), "{line}");
    let seconds: u64 = line
        .split("seconds=")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(seconds <= 3, "the second start took {seconds} s: {line}");
}
