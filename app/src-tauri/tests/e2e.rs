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
use dienstwerk_core::domain::quarters;
use dienstwerk_core::types::Date;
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
    /// Settings and state only through the XDG folders (as a real installation; no DIENSTWERK_* folders).
    xdg_only: bool,
}

impl Home {
    fn new() -> Home {
        Home {
            dir: tempfile::tempdir().unwrap(),
            xdg_only: false,
        }
    }

    fn xdg_only() -> Home {
        Home {
            xdg_only: true,
            ..Home::new()
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn apply(&self, cmd: &mut Command) {
        let p = self.path();
        if self.xdg_only {
            cmd.env_remove("DIENSTWERK_CONFIG_DIR")
                .env_remove("DIENSTWERK_STATE_DIR")
                .env_remove("UV_TOOL_DIR");
        } else {
            cmd.env("DIENSTWERK_CONFIG_DIR", p.join("config"))
                .env("DIENSTWERK_STATE_DIR", p.join("state"));
        }
        cmd.env("XDG_DATA_HOME", p.join("xdg-data"))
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

    /// Wait for an element (CSS selector) and return its WebDriver id.
    fn find(&self, selector: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(found) = self.post("/element", &json!({"using": "css selector", "value": selector})) {
                return found
                    .as_object()
                    .and_then(|o| o.values().next())
                    .and_then(Value::as_str)
                    .unwrap()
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

    /// Wait for an element and return its text.
    fn text(&self, selector: &str) -> String {
        let element = self.find(selector);
        self.get(&format!("/element/{element}/text"))
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    /// Wait until an element's text contains `expected`; returns the text.
    fn wait_text(&self, selector: &str, expected: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let text = self.text(selector);
            if text.contains(expected) {
                return text;
            }
            if Instant::now() >= deadline {
                self.screenshot("failure");
                panic!("{selector}: expected {expected:?}, found {text:?}");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn click(&self, selector: &str) {
        let element = self.find(selector);
        // into the middle: at the lower edge it may be under the sticky bar of the services list
        let script = "document.querySelector(arguments[0])?.scrollIntoView({ block: 'center' }); return true;";
        self.script(script, &[json!(selector)]);
        self.post(&format!("/element/{element}/click"), &json!({}));
    }

    /// Replace the text of an input.
    fn fill(&self, selector: &str, text: &str) {
        let element = self.find(selector);
        self.post(&format!("/element/{element}/clear"), &json!({}));
        self.post(&format!("/element/{element}/value"), &json!({"text": text}));
    }

    /// The full text content of an element (WebDriver's text leaves out cut-off cells, e.g. with ellipsis).
    fn content(&self, selector: &str) -> String {
        self.find(selector);
        let script = "return document.querySelector(arguments[0]).textContent;";
        let value = self.post("/execute/sync", &json!({"script": script, "args": [selector]}));
        value.and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
    }

    /// Run JavaScript in the window (e.g. to choose an option of a select).
    /// The string a script returns.
    fn eval(&self, script: &str) -> String {
        let value = self.post("/execute/sync", &json!({"script": script, "args": []}));
        value.and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
    }

    fn script(&self, script: &str, args: &[Value]) {
        self.post("/execute/sync", &json!({"script": script, "args": args}));
    }

    /// Choose the option with this text in a select – once the page has it (forms load their choices
    /// asynchronously; choosing too early silently changed nothing, see CI run 45937525367).
    fn choose(&self, selector: &str, option: &str) {
        let script = "const s = document.querySelector(arguments[0]); \
                      const o = s && [...s.options].find(o => o.text === arguments[1]); \
                      if (!o) return ''; \
                      s.value = o.value; s.dispatchEvent(new Event('change', { bubbles: true })); return 'ok';";
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let done = self.post("/execute/sync", &json!({"script": script, "args": [selector, option]}));
            if done.as_ref().and_then(Value::as_str) == Some("ok") {
                return;
            }
            if Instant::now() >= deadline {
                self.screenshot("failure");
                panic!("option {option:?} of {selector} not found");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Press a key in the window (as the keyboard does; `mods`: e.g. `{"altKey": true}`).
    fn press(&self, key: &str, code: &str, mods: &Value) {
        let script = "const o = Object.assign({ key: arguments[0], code: arguments[1], bubbles: true, cancelable: true }, arguments[2]); \
                      (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', o)); return true;";
        self.script(script, &[json!(key), json!(code), mods.clone()]);
    }

    /// The value an async script hands to its callback (the last argument), e.g. a Tauri command's answer.
    fn eval_async(&self, script: &str) -> Value {
        self.post("/execute/async", &json!({"script": script, "args": []}))
            .unwrap_or(Value::Null)
    }

    /// Set a field the way typing does and leave it (fires `input` and `change`).
    fn type_and_leave(&self, selector: &str, text: &str) {
        self.fill(selector, text);
        let script = "const el = document.querySelector(arguments[0]); \
                      el.dispatchEvent(new Event('change', { bubbles: true })); return true;";
        self.script(script, &[json!(selector)]);
    }

    fn screenshot(&self, name: &str) {
        // without GPU the virtual display paints a little later than the page changes
        std::thread::sleep(Duration::from_millis(400));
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
            .text("[data-testid=wizard]")
            .contains("noch kein Datenbestand eingerichtet")
    );
    assert!(
        window
            .text("footer")
            .starts_with(concat!("Dienstwerk ", env!("CARGO_PKG_VERSION")))
    );
    window.screenshot("c2-wizard-start");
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
    window.wait_text("[data-testid=totals]", "1 Dienst ");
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
    // (display 499: the drivers use port / 10, i.e. 450, 451, … – a shared display breaks both tests)
    cmd.args(["--", "xvfb-run", "-n", "499", "sh", "-c", &script])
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

#[test]
fn wizard_creates_a_data_set_with_profile_and_import() {
    if !enabled() {
        return;
    }
    let home = Home::new();
    let driver = Driver::start(&home, 4520);
    let window = driver.session();
    window.click("[data-testid=choose-new]");
    let data = home.path().join("Dokumente/Dienstwerk");
    window.fill("[data-testid=field-path]", data.to_str().unwrap());
    window.wait_text("[data-testid=folder-hint]", "wird neu angelegt");
    window.fill("[data-testid=field-device_name]", "Laptop");
    window.screenshot("c2-folder");
    window.click("[data-testid=setup]");

    // personal data: a wrong IBAN is marked, then saved
    window.fill("[data-testid=field-surname]", "Muster");
    window.fill("[data-testid=field-given_name]", "Maria");
    window.fill("[data-testid=field-birth_date]", "1.1.1980");
    window.fill("[data-testid=field-iban]", "AT61 1904 3002 3457 3202");
    window.click("[data-testid=save-profile]");
    window.wait_text("#iban-help", "ungültig");
    window.screenshot("c2-profile-error");
    window.fill("[data-testid=field-iban]", "AT61 1904 3002 3457 3201");
    window.click("[data-testid=save-profile]");

    // CSV import: check first, then import
    let templates = repo().join("csv-templates");
    window.fill(
        "[data-testid=field-services]",
        templates.join("services.csv").to_str().unwrap(),
    );
    window.fill(
        "[data-testid=field-venues]",
        templates.join("venues.csv").to_str().unwrap(),
    );
    window.click("[data-testid=check-import]");
    window.wait_text("[data-testid=import-report]", "keine Fehler");
    window.click("[data-testid=run-import]");
    window.wait_text("[data-testid=import-done]", "Importiert: 1 Dienste");
    window.screenshot("c2-import");
    window.click("[data-testid=finish]");
    window.wait_text("[data-testid=totals]", "1 Dienst ");
    assert!(window.text("footer").contains("Gerät: Laptop"));
    window.close_window();

    let status = home.cli_within(&["status"], Duration::from_secs(10));
    assert!(
        status.contains("Gerät:            Laptop") && status.contains("Dienste:          1"),
        "{status}"
    );
    assert!(status.contains(&data.display().to_string()), "{status}");
    let profile = std::fs::read_to_string(home.path().join("config/profile.toml")).unwrap();
    assert!(
        profile.contains("surname = \"Muster\"") && profile.contains("birth_date = \"01.01.1980\""),
        "{profile}"
    );
    assert!(profile.contains("iban = \"AT61 1904 3002 3457 3201\""), "{profile}");
}

#[test]
fn wizard_opens_an_existing_data_set() {
    if !enabled() {
        return;
    }
    // another device created the data set; the folder arrived here (e.g. through Syncthing)
    let other = Home::new();
    other.cli(&["init", "Geteilt", "--new", "--device-name", "Büro"]);
    let templates = repo().join("csv-templates");
    other.cli(&[
        "import",
        templates.join("services.csv").to_str().unwrap(),
        "--venues",
        templates.join("venues.csv").to_str().unwrap(),
    ]);
    let shared = other.path().join("Geteilt");

    let home = Home::new();
    let driver = Driver::start(&home, 4530);
    let window = driver.session();
    window.click("[data-testid=choose-open]");
    window.fill("[data-testid=field-path]", home.path().join("leer").to_str().unwrap());
    window.wait_text("[data-testid=folder-hint]", "kein Datenbestand gefunden");
    window.fill("[data-testid=field-path]", shared.to_str().unwrap());
    window.wait_text("[data-testid=folder-hint]", "Datenbestand gefunden.");
    window.fill("[data-testid=field-device_name]", "Laptop");
    window.click("[data-testid=setup]");
    window.click("[data-testid=skip-profile]");
    window.click("[data-testid=skip-import]");
    window.wait_text("[data-testid=totals]", "1 Dienst ");
    window.screenshot("c2-opened");
    window.close_window();
    let status = home.cli_within(&["status"], Duration::from_secs(10));
    assert!(status.contains("Gerät:            Laptop"), "{status}");
}

#[test]
fn several_data_sets_test_data_marked_most_recent_opens() {
    if !enabled() {
        return;
    }
    let home = Home::new();
    home.cli(&["init", "Daten", "--new", "--device-name", "Laptop"]);
    let templates = repo().join("csv-templates");
    home.cli(&[
        "import",
        templates.join("services.csv").to_str().unwrap(),
        "--venues",
        templates.join("venues.csv").to_str().unwrap(),
    ]);
    let driver = Driver::start(&home, 4540);

    // the main data set opens; a test data set is added
    let window = driver.session();
    assert_eq!(window.text("[data-testid=dataset-label]"), "Daten");
    window.click("[data-testid=nav-datasets]");
    assert!(window.text("[data-testid=datasets]").contains("Hauptdatenbestand"));
    window.click("[data-testid=add-dataset]");
    window.click("[data-testid=choose-new]");
    window.fill("[data-testid=field-path]", home.path().join("Test").to_str().unwrap());
    window.fill("[data-testid=field-label]", "Spielwiese");
    window.click("[data-testid=test-data]");
    window.click("[data-testid=setup]");
    window.click("[data-testid=skip-import]");
    assert_eq!(window.text("[data-testid=dataset-label]"), "Spielwiese");
    window.wait_text("[data-testid=totals]", "0 Dienste");
    assert_eq!(window.text("[data-testid=test-badge]"), "Testdaten");
    window.screenshot("c3-test-data");

    // back to the main data set
    window.click("[data-testid=nav-datasets]");
    window.wait_text("[data-testid=datasets]", "Spielwiese");
    window.screenshot("c3-list");
    window.click("[data-testid=dataset-Daten] [data-testid=open-dataset]");
    assert_eq!(window.text("[data-testid=dataset-label]"), "Daten");
    window.wait_text("[data-testid=totals]", "1 Dienst ");
    window.close_window();

    // the most recently used one opens on the next start
    let window = driver.session();
    assert_eq!(window.text("[data-testid=dataset-label]"), "Daten");
    window.click("[data-testid=nav-datasets]");
    window.click("[data-testid=dataset-Spielwiese] [data-testid=open-dataset]");
    assert_eq!(window.text("[data-testid=dataset-label]"), "Spielwiese");
    window.close_window();
    let window = driver.session();
    assert_eq!(window.text("[data-testid=dataset-label]"), "Spielwiese");
    let key_dirs: Vec<_> = std::fs::read_dir(home.path().join("state/datasets")).unwrap().collect();
    assert_eq!(key_dirs.len(), 1, "own local folder for the further data set");

    // removing it from the list keeps its folder
    window.click("[data-testid=nav-datasets]");
    window.click("[data-testid=dataset-Daten] [data-testid=open-dataset]");
    window.click("[data-testid=nav-datasets]");
    window.click("[data-testid=dataset-Spielwiese] [data-testid=remove-dataset]");
    window.click("[data-testid=confirm-remove]");
    let list = window.text("[data-testid=datasets]");
    assert!(!list.contains("Spielwiese") && list.contains("Daten"), "{list}");
    assert!(home.path().join("Test/dienstwerk.sqlite").exists());
    window.close_window();

    // 1.x and the command line still use the main data set
    let status = home.cli_within(&["status"], Duration::from_secs(10));
    assert!(
        status.contains(&home.path().join("Daten").display().to_string()),
        "{status}"
    );
}

/// A data set with the CSV template imported (one paid service, Nr. 1).
fn home_with_data() -> Home {
    let home = Home::new();
    home.cli(&["init", "Daten", "--new", "--device-name", "Laptop"]);
    let templates = repo().join("csv-templates");
    home.cli(&[
        "import",
        templates.join("services.csv").to_str().unwrap(),
        "--venues",
        templates.join("venues.csv").to_str().unwrap(),
    ]);
    home
}

#[test]
fn services_entry_limit_edit_paid_delete() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4550);
    let w = driver.session();

    // quick entry with shorthand; defaults of the venue
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    w.type_and_leave("[data-testid=field-date]", "20.4.25");
    w.type_and_leave("[data-testid=field-start_time]", "10");
    w.type_and_leave("[data-testid=field-note]", "Ostersonntag");
    w.click("[data-testid=save]");
    w.wait_text("[data-testid=notes]", "Dienst Nr. 2 gespeichert (Sonntag, 20.04.2025)");
    w.wait_text("[data-testid=totals]", "2 Dienste");
    assert!(w.text("[data-testid=service-2]").contains("10:00"));

    // validation error and live warning
    w.type_and_leave("[data-testid=field-date]", "31.02.2025");
    w.click("[data-testid=save]");
    w.wait_text("[data-testid=error-date]", "kein existierendes Datum");
    w.type_and_leave("[data-testid=field-date]", "20.04.2025");
    w.type_and_leave("[data-testid=field-start_time]", "10:00");
    w.wait_text("[data-testid=live-warnings]", "doppelt erfasst?");

    // the daily limit: move the night service to Saturday
    w.type_and_leave("[data-testid=field-start_time]", "530");
    w.type_and_leave("[data-testid=field-note]", "Osternacht");
    w.click("[data-testid=save]");
    w.wait_text("[data-testid=limit-dialog]", "Tageslimit überschritten");
    w.screenshot("c4-limit");
    assert!(
        w.text("[data-testid=limit-shift]")
            .contains("auf Samstag, 19.04.2025 verschieben")
    );
    w.click("[data-testid=limit-shift]");
    w.wait_text("[data-testid=notes]", "Dienst auf Samstag, 19.04.2025 verschoben");
    assert!(w.text("[data-testid=service-3]").contains("Sa 19.04.2025"));
    w.screenshot("c4-services");

    // edit: another fee
    w.click("[data-testid=service-2] button");
    w.wait_text("[data-testid=service-title]", "Dienst Nr. 2");
    w.type_and_leave("[data-testid=field-fee]", "25");
    w.screenshot("c4-edit");
    w.click("[data-testid=save-edit]");
    w.wait_text("[data-testid=service-2]", "25,00 €");

    // paid today, undo
    w.click("[data-testid=service-3] [data-testid=paid-today]");
    w.wait_text("[data-testid=service-3]", "bezahlt");
    w.click("[data-testid=undo]");
    w.wait_text("[data-testid=service-3]", "offen");

    // delete, undo; delete again and restore from the trash
    w.click("[data-testid=service-3] button");
    w.click("[data-testid=delete-service]");
    w.wait_text("[data-testid=notes]", "Dienst Nr. 3 gelöscht.");
    w.wait_text("[data-testid=totals]", "2 Dienste");
    w.click("[data-testid=undo]");
    w.wait_text("[data-testid=totals]", "3 Dienste");
    w.click("[data-testid=service-3] button");
    w.click("[data-testid=delete-service]");
    w.click("[data-testid=nav-trash]");
    w.wait_text("[data-testid=trash]", "Osternacht");
    w.click("[data-testid=restore]");
    w.wait_text("[data-testid=notes]", "Dienst Nr. 3 wiederhergestellt.");

    // search filter
    w.click("[data-testid=nav-services]");
    w.fill("[data-testid=filter-search]", "oster");
    w.click("[data-testid=filters] button[type=submit]");
    w.wait_text("[data-testid=totals]", "2 Dienste");
    w.close_window();

    let list = home.cli_within(&["list"], Duration::from_secs(10));
    assert!(
        list.contains("Ostersonntag") && list.contains("25,00 €") && list.contains("19.04.2025"),
        "{list}"
    );
}

#[test]
fn places_and_payers() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4560);
    let w = driver.session();
    w.click("[data-testid=nav-catalog]");
    w.wait_text("[data-testid=venues]", "Eidenberg");

    // a new venue with a new payer
    w.click("[data-testid=new-venue]");
    w.fill("[data-testid=field-name]", "St. Anna");
    w.fill("[data-testid=field-new_payer_short]", "Nordtal");
    w.fill("[data-testid=field-new_payer_name]", "Pfarrteilgemeinde Nordtal");
    w.fill("[data-testid=field-default_fee]", "25");
    w.fill("[data-testid=field-default_time]", "930");
    w.click("[data-testid=save-venue]");
    w.wait_text("[data-testid=notes]", "Ort „St. Anna“ angelegt.");
    let row = w.text("[data-testid=\"venue-St. Anna\"]");
    assert!(
        row.contains("Nordtal") && row.contains("25,00") && row.contains("09:30"),
        "{row}"
    );
    w.screenshot("c4-catalog");

    // a duplicate name is marked at the field
    w.click("[data-testid=new-venue]");
    w.fill("[data-testid=field-name]", "Eidenberg");
    w.click("[data-testid=save-venue]");
    w.wait_text("#name-help", "bereits einen Ort");
    w.click("[data-testid=nav-catalog]");

    // payers: a cycle is refused
    w.click("[data-testid=payer-Eidenberg] [data-testid=edit-payer]");
    w.wait_text("h2", "Zahler „Eidenberg“");
    w.choose("[data-testid=field-parent_id]", "Nordtal");
    w.click("[data-testid=save-payer]");
    w.wait_text("[data-testid=notes]", "Zahler „Eidenberg“ gespeichert.");
    w.click("[data-testid=payer-Nordtal] [data-testid=edit-payer]");
    w.choose("[data-testid=field-parent_id]", "Eidenberg");
    w.click("[data-testid=save-payer]");
    w.wait_text("[data-testid=error-parent_id]", "Kreis");
    w.click("[data-testid=nav-catalog]");

    // a venue with services can't be deleted
    w.click("[data-testid=venue-Eidenberg] [data-testid=edit-venue]");
    w.click("[data-testid=delete-venue]");
    w.wait_text("[data-testid=notes]", "kann nicht gelöscht werden");
    w.close_window();
}

/// Personal data for the form (made up).
/// The diocese's form files of the developer's working copy (not in git – they are not ours to distribute).
fn local_form_files() -> Option<Vec<PathBuf>> {
    let files: Vec<PathBuf> = ["linz_kfp_v1", "linz_kfp_q_v1", "linz_kfp_2t_v1"]
        .iter()
        .map(|id| {
            repo()
                .join("crates/dienstwerk-core/forms")
                .join(id)
                .join("template.xlsx")
        })
        .collect();
    let complete = files.iter().all(|f| f.is_file());
    if !complete {
        eprintln!("skipped: the diocese's form templates are not in this working copy (they are not distributed)");
    }
    complete.then_some(files)
}

/// Put the forms into `vorlagen/` of the data folder, as the import in the settings does; `false` if missing.
fn install_forms(home: &Home) -> bool {
    let Some(files) = local_form_files() else { return false };
    let target = home.path().join("Daten/vorlagen");
    std::fs::create_dir_all(&target).unwrap();
    for (i, f) in files.iter().enumerate() {
        std::fs::copy(f, target.join(format!("form{i}.xlsx"))).unwrap();
    }
    true
}

fn write_profile(home: &Home) {
    let config = home.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("profile.toml"),
        "surname = \"Muster\"\ngiven_name = \"Maria\"\nsvnr = \"1237010180\"\nbirth_date = \"01.01.1980\"\n\
         address = \"Hauptstraße 1, 4000 Musterort\"\niban = \"AT61 1904 3002 3457 3201\"\npayment_method = \"transfer\"\n",
    )
    .unwrap();
}

#[test]
fn requests_and_payments() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    if !install_forms(&home) {
        return;
    }
    write_profile(&home);
    let driver = Driver::start(&home, 4570);
    let w = driver.session();

    // two services of Q3/2026 (over, so the quarterly form is suggested)
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    for (date, note) in [("6.9.2026", "Erntedank"), ("13.9.2026", "Jubiläum")] {
        w.type_and_leave("[data-testid=field-date]", date);
        w.type_and_leave("[data-testid=field-note]", note);
        w.click("[data-testid=save]");
        w.wait_text("[data-testid=notes]", "gespeichert");
    }

    // select → preview → generate
    w.click("[data-testid=nav-requests]");
    w.click("[data-testid=new-request]");
    let group = w.wait_text("[data-testid=select-group]", "Q3/2026");
    assert!(group.contains("Quartalsformular"), "{group}");
    // (WebDriver's text leaves out the cut-off table cells of the group)
    let page = w.content("[data-testid=select-group]");
    assert!(page.contains("Erntedank") && page.contains("Jubiläum"), "{page}");
    w.fill("[data-testid=field-activity]", "Organist:in");
    w.screenshot("c4-request-select");
    w.click("[data-testid=preview]");
    let form = w.wait_text("[data-testid=preview-form]", ".xlsx");
    assert!(form.contains("Muster_Eidenberg_2026_Q3.xlsx"), "{form}");
    w.click("[data-testid=generate]");
    w.wait_text("[data-testid=created]", "Anforderung Nr. 2, Entwurf");
    assert!(
        home.path()
            .join("Daten/requests/2026/Muster_Eidenberg_2026_Q3.xlsx")
            .exists()
    );

    // the request: submit, take back, submit again
    w.click("[data-testid=created] li button:nth-of-type(3)");
    w.wait_text("[data-testid=request-title]", "Anforderung Nr. 2");
    w.type_and_leave("[data-testid=field-submit_date]", "1.10.2026");
    w.click("[data-testid=submit-request]");
    w.wait_text("[data-testid=notes]", "als eingereicht markiert (01.10.2026)");
    w.screenshot("c4-request");
    w.click("[data-testid=unsubmit-request]");
    w.wait_text("[data-testid=request-title]", "Entwurf");
    w.click("[data-testid=submit-request]");
    w.wait_text("[data-testid=request-title]", "eingereicht");

    // the payment for it
    w.click("[data-testid=nav-payments]");
    w.click("[data-testid=new-payment]");
    let groups = w.wait_text("main", "Anforderung Nr. 2");
    assert!(groups.contains("Q3/2026"), "{groups}");
    w.click("[data-testid=pick-2]");
    w.click("[data-testid=pick-3]");
    w.click("[data-testid=save-payment]");
    w.wait_text("[data-testid=notes]", "Zahlung über 40,00 € für 2 Dienst(e) erfasst.");

    // edit: another amount, then back to the sum; take a service out; delete
    w.click("[data-testid=open-payment]");
    w.wait_text("[data-testid=payment-title]", "über 40,00 €");
    w.fill("[data-testid=field-amount]", "30");
    w.click("[data-testid=save-payment]");
    w.wait_text("[data-testid=mismatch]", "die Dienste ergeben 40,00 €");
    w.screenshot("c4-payment");
    w.click("[data-testid=match-amount]");
    w.wait_text("[data-testid=notes]", "Betrag auf 40,00 € gesetzt");
    w.click("[data-testid=unlink-3]");
    w.wait_text("[data-testid=notes]", "aus der Zahlung entfernt");
    w.click("[data-testid=delete-payment]");
    w.click("[data-testid=confirm-delete-payment]");
    w.wait_text(
        "[data-testid=notes]",
        "Zahlung gelöscht – 1 Dienst(e) gelten wieder als unbezahlt.",
    );
    w.close_window();

    let list = home.cli_within(&["list", "--year", "2026"], Duration::from_secs(10));
    assert!(list.contains("angefordert"), "{list}");
}

/// Buttons and badges whose text barely differs from what is behind it (contrast below 3:1), one per line.
const UNREADABLE: &str = r"
    const rgba = (c) => { const m = c.match(/[\d.]+/g).map(Number); return [m[0], m[1], m[2], m[3] ?? 1]; };
    const over = (top, under) => [0, 1, 2].map((i) => top[i] * top[3] + under[i] * (1 - top[3])).concat(1);
    const behind = (el) => {
      const layers = [];
      for (let e = el; e; e = e.parentElement) layers.push(rgba(getComputedStyle(e).backgroundColor));
      return layers.reverse().reduce((under, top) => over(top, under), [255, 255, 255, 1]);
    };
    const light = (c) => {
      const f = c.slice(0, 3).map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
      return 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2];
    };
    return [...document.querySelectorAll('button, summary, .badge')]
      .filter((el) => el.offsetParent && !el.disabled && el.textContent.trim())
      .map((el) => {
        const bg = behind(el);
        const [a, b] = [light(over(rgba(getComputedStyle(el).color), bg)), light(bg)].sort((x, y) => y - x);
        return [(a + 0.05) / (b + 0.05), el.textContent.trim()];
      })
      .filter(([ratio]) => ratio < 3).map(([ratio, text]) => ratio.toFixed(1) + ' ' + text).join('\n');";

/// Every page in light and dark mode: the text of buttons and badges can be read.
#[test]
fn buttons_are_readable_in_both_themes() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4700);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    for (date, note) in [(Date::today(), "Heute"), (Date::today().add_days(1).unwrap(), "Morgen")] {
        w.type_and_leave("[data-testid=field-date]", &date.german());
        w.type_and_leave("[data-testid=field-note]", note);
        w.click("[data-testid=save]");
        w.wait_text("[data-testid=services]", note);
    }
    // no colour transitions: measured right after switching
    w.script(
        "const s = document.createElement('style'); s.textContent = '* { transition: none !important; }'; \
         document.head.append(s); return true;",
        &[],
    );
    let mut bad = Vec::new();
    for theme in ["light", "dark"] {
        w.script(
            "document.documentElement.dataset.theme = arguments[0]; return true;",
            &[json!(theme)],
        );
        for page in ["overview", "requests", "payments", "catalog", "datasets", "services"] {
            w.click(&format!("[data-testid=nav-{page}]"));
            wait_for(|| w.eval("return document.querySelector('main h2, main article') ? 'da' : '';") == "da");
            for line in w.eval(UNREADABLE).lines() {
                bad.push(format!("{theme}, {page}: {line}"));
            }
            if page == "overview" || page == "services" {
                w.screenshot(&format!("h1-{theme}-{page}"));
            }
        }
        w.click("[data-testid=view-calendar]");
        w.wait_text("[data-testid=calendar]", "Mo");
        wait_for(|| w.eval("return document.querySelector('.chip') ? 'da' : '';") == "da");
        for line in w.eval(UNREADABLE).lines() {
            bad.push(format!("{theme}, calendar: {line}"));
        }
        w.screenshot(&format!("h1-{theme}-calendar"));
        w.click("[data-testid=view-list]");
    }
    assert!(bad.is_empty(), "hard to read:\n{}", bad.join("\n"));
    w.close_window();
}

/// Three services of Q3/2026 in the light theme.
fn three_in_q3(w: &Session<'_>) {
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    w.script("document.documentElement.dataset.theme = 'light'; return true;", &[]);
    for (date, note) in [
        ("5.7.2026", "Juli"),
        ("6.9.2026", "Erntedank"),
        ("13.9.2026", "Jubiläum"),
    ] {
        w.type_and_leave("[data-testid=field-date]", date);
        w.type_and_leave("[data-testid=field-note]", note);
        w.click("[data-testid=save]");
        w.wait_text("[data-testid=notes]", "gespeichert");
        w.wait_text("[data-testid=services]", note);
    }
}

/// The monthly chart above the services list and on the overview: amount or number of services.
#[test]
fn monthly_charts() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4710);
    let w = driver.session();
    three_in_q3(&w);

    // the chart follows the filters: all (January 2025 to September 2026), then one year
    w.wait_text(
        "[data-testid=list-chart] [data-testid=chart-title]",
        "Betrag pro Monat 2025–2026",
    );
    wait_content(&w, "[data-testid=month-2026-09]", "Sep 2026: 2 Dienste, 40,00 €");
    w.script(
        "document.querySelector('[data-testid=chart]').scrollIntoView({ block: 'center' }); return true;",
        &[],
    );
    w.screenshot("h1-list-chart-years");
    w.click("[data-testid=chart-count]");
    w.wait_text("[data-testid=chart-title]", "Dienste pro Monat 2025–2026");
    w.choose("select[aria-label=Jahr]", "2026");
    w.wait_text("[data-testid=chart-title]", "Dienste pro Monat 2026");
    w.wait_text("[data-testid=list-chart]", "3 Dienste nach aktuellem Filter");
    wait_content(&w, "[data-testid=month-2026-12]", "0 Dienste");
    w.fill("[data-testid=filter-search]", "Erntedank");
    w.script(
        "document.querySelector('[data-testid=filters]').requestSubmit(); return true;",
        &[],
    );
    wait_content(&w, "[data-testid=month-2026-09]", "Sep 2026: 1 Dienst, 20,00 €");
    w.screenshot("h1-list-chart");

    // the overview has the same switch (and remembers the choice)
    w.click("[data-testid=nav-overview]");
    w.wait_text("[data-testid=chart-title]", "Dienste pro Monat 2026");
    w.script(
        "document.querySelector('[data-testid=chart]').scrollIntoView({ block: 'center' }); return true;",
        &[],
    );
    w.screenshot("h1-overview-chart");
    w.click("[data-testid=chart-amount]");
    w.wait_text("[data-testid=chart-title]", "Betrag pro Monat 2026");

    w.close_window();
}

/// A whole request marked as paid, from the list (on a given day) and from its page.
#[test]
fn request_paid_as_a_whole() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4720);
    let w = driver.session();
    three_in_q3(&w);

    // one request for the three, on paper
    w.click("[data-testid=nav-requests]");
    w.click("[data-testid=new-request]");
    w.wait_text("[data-testid=preview]", "Vorschau (3 Dienste)");
    w.click("[data-testid=manual]");
    w.wait_text("[data-testid=request-2]", "eingereicht");
    assert_eq!(
        w.eval("return document.querySelectorAll('[data-testid=mark-paid]').length.toString();"),
        "1",
        "not offered for the request paid already"
    );

    // paid on a given day, from the list
    w.screenshot("h1-requests");
    assert_eq!(
        w.eval(
            "const d = document.querySelector('[data-testid=requests]').parentElement; \
             return d.scrollWidth <= d.clientWidth ? 'fits' : 'too wide';"
        ),
        "fits"
    );
    w.click("[data-testid=request-2] [data-testid=mark-paid]");
    w.wait_text("[data-testid=pay-request]", "60,00 € für 3 Dienste");
    assert_eq!(value(&w, "[data-testid=field-paid_on]"), Date::today().german());
    w.screenshot("h1-pay-request");
    w.type_and_leave("[data-testid=field-paid_on]", "Unsinn");
    w.click("[data-testid=pay-request-save]");
    w.wait_text("[data-testid=pay-request-error]", "Datum");
    w.type_and_leave("[data-testid=field-paid_on]", "20.10.2026");
    w.click("[data-testid=pay-request-save]");
    w.wait_text(
        "[data-testid=notes]",
        "Anforderung Nr. 2 als bezahlt erfasst: 60,00 € für 3 Dienste, erhalten am 20.10.2026.",
    );
    wait_for(|| w.eval("return document.querySelector('[data-testid=mark-paid]') ? 'da' : 'weg';") == "weg");
    wait_content(&w, "[data-testid=request-2] .paid-cell", "ja");
    w.screenshot("h1-request-paid");
    w.click("[data-testid=undo]");
    w.wait_text(
        "[data-testid=request-2] [data-testid=mark-paid]",
        "Als bezahlt markieren",
    );

    // a draft too: the link leads to the payment form with its services ticked
    w.click("[data-testid=request-2] button.count");
    w.click("[data-testid=unsubmit-request]");
    w.wait_text("[data-testid=request-title]", "Entwurf");
    w.click("[data-testid=mark-paid]");
    w.click("[data-testid=pay-request-more]");
    w.wait_text("main", "Anforderung Nr. 2");
    wait_for(|| w.eval("return document.querySelectorAll('main tbody input:checked').length.toString();") == "3");

    // … and today, from its page
    w.click("[data-testid=nav-requests]");
    w.click("[data-testid=request-2] button.count");
    w.click("[data-testid=mark-paid]");
    w.screenshot("h1-pay-request-page");
    w.click("[data-testid=pay-request-save]");
    w.wait_text(
        "[data-testid=notes]",
        &format!("erhalten am {}", Date::today().german()),
    );
    w.wait_text("[data-testid=notes]", "noch ein Entwurf");
    w.wait_text("[data-testid=request-items]", "3 von 3 bezahlt");
    w.click("[data-testid=nav-payments]");
    w.wait_text("[data-testid=payments]", &Date::today().german());
    w.close_window();
}

/// Series, the time filter, the calendar, copying a service, the CSV export and the update setting.
#[test]
fn series_calendar_and_export() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4690);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    let today = Date::today();
    // a Sunday after today, and three more
    let mut first = today.add_days(1).unwrap();
    while first.weekday_index() != 6 {
        first = first.add_days(1).unwrap();
    }
    let last = first.add_days(21).unwrap();
    w.type_and_leave("[data-testid=field-date]", &first.german());
    w.type_and_leave("[data-testid=field-note]", "Sonntagsmesse");
    w.click("[data-testid=series] summary");
    w.type_and_leave("[data-testid=series-until]", &last.german());
    w.screenshot("g6-series");
    w.click("[data-testid=save-series]");
    w.wait_text("[data-testid=notes]", "4 Dienste gespeichert");
    w.wait_text("[data-testid=totals]", "5 Dienste");
    // the whole series is one step
    w.click("[data-testid=undo-btn]");
    w.wait_text(
        "[data-testid=notes]",
        "Rückgängig gemacht: 4 Dienste angelegt (Nr. 2, 3, 4, 5).",
    );
    w.wait_text("[data-testid=totals]", "1 Dienst ");
    w.click("[data-testid=redo-btn]");
    w.wait_text("[data-testid=totals]", "5 Dienste");

    // when: all four are still to come, none is today
    w.choose("[data-testid=filter-when]", "im Voraus");
    w.wait_text("[data-testid=totals]", "4 Dienste");
    w.choose("[data-testid=filter-when]", "heute");
    w.wait_text("[data-testid=totals]", "0 Dienste");
    w.choose("[data-testid=filter-when]", "Jeder Zeitpunkt");
    w.wait_text("[data-testid=totals]", "5 Dienste");

    // CSV of exactly the filtered list (the save dialog is the desktop's; here the command directly)
    let csv = home.path().join("Dienste.csv");
    let script = format!(
        "const done = arguments[arguments.length - 1]; \
         const filter = {{ year: '', month: '', venue_id: '', payer_id: '', status: '', when: 'voraus', settlement: '', \
                           date: '', search: '', sort: 'datum_auf' }}; \
         window.__TAURI_INTERNALS__.invoke('export_services_csv', {{ filter, path: {:?} }}).then(n => done(n.text), e => done('error: ' + e.message));",
        csv.display().to_string()
    );
    let answer = w.eval_async(&script);
    assert!(
        answer.as_str().unwrap_or_default().starts_with("4 Dienste exportiert"),
        "{answer}"
    );
    let text = std::fs::read_to_string(&csv).unwrap();
    assert_eq!(text.lines().count(), 5, "{text}");
    assert!(text.lines().nth(1).unwrap().contains(&first.german()), "{text}");

    // calendar of the month of the first one
    w.click("[data-testid=view-calendar]");
    w.wait_text("[data-testid=calendar]", "Mo");
    let cell = format!("[data-testid=cal-{}]", first.iso());
    if w.eval(&format!("return document.querySelector('{cell}') ? 'da' : 'weg';")) == "weg" {
        w.click("[data-testid=cal-next]");
    }
    wait_content(&w, &cell, "Eidenberg");
    w.screenshot("g6-calendar");
    w.click(&format!("{cell} .chip"));
    w.wait_text("[data-testid=copy-service]", "Kopieren");
    w.click("[data-testid=copy-service]");
    w.wait_text("[data-testid=notes]", "Kopie");
    assert_eq!(
        value(&w, "[data-testid=entry] [data-testid=field-note]"),
        "Sonntagsmesse"
    );
    w.click("[data-testid=view-list]");
    w.wait_text("[data-testid=totals]", "Dienst");

    // the notice of new versions is off unless switched on (here never asked: no internet in tests)
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-settings]");
    let prefs = home.path().join("config/desktop.toml");
    for state in ["on", "off"] {
        w.click("[data-testid=update-check-toggle]");
        wait_for(|| {
            std::fs::read_to_string(&prefs)
                .unwrap_or_default()
                .contains(&format!("update_check = \"{state}\""))
        });
    }
    w.close_window();
}

/// Wait until `done` holds (at most 10 s).
fn wait_for(done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(done(), "waited 10 s in vain");
}

/// Wait for text in an element's full content (also text cut off with an ellipsis).
fn wait_content(w: &Session<'_>, selector: &str, text: &str) {
    wait_for(|| w.content(selector).contains(text));
}

/// Undo and redo: shortcuts, the buttons in the header and in the note; typing keeps its own Ctrl+Z.
#[test]
fn undo_and_redo() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4680);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    let undo_off = "return document.querySelector('[data-testid=undo-btn]').disabled ? 'aus' : 'an';";
    assert_eq!(w.eval(undo_off), "aus", "nothing to undo at the start");
    w.type_and_leave("[data-testid=field-date]", "6.12.2026");
    w.type_and_leave("[data-testid=field-note]", "Nikolaus");
    w.click("[data-testid=save]");
    w.wait_text("[data-testid=notes]", "gespeichert");
    w.wait_text("[data-testid=totals]", "2 Dienste");

    // in a text field Ctrl+Z belongs to the field
    w.script(
        "document.querySelector('[data-testid=field-note]').focus(); return true;",
        &[],
    );
    w.press("z", "KeyZ", &json!({"ctrlKey": true}));
    std::thread::sleep(Duration::from_millis(800));
    assert!(w.text("[data-testid=totals]").contains("2 Dienste"));

    // elsewhere it undoes the last change
    w.script("document.activeElement.blur(); return true;", &[]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.eval(undo_off) != "an" && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    w.press("z", "KeyZ", &json!({"ctrlKey": true}));
    w.wait_text("[data-testid=notes]", "Rückgängig gemacht: Dienst Nr. 2 angelegt.");
    w.wait_text("[data-testid=totals]", "1 Dienst");
    w.screenshot("g5-undone");
    w.click("[data-testid=undo]"); // the note's "Wiederholen"
    w.wait_text("[data-testid=notes]", "Wiederhergestellt: Dienst Nr. 2 angelegt.");
    w.wait_text("[data-testid=services]", "Nikolaus");

    // the buttons in the header, and Ctrl+Y
    w.click("[data-testid=undo-btn]");
    w.wait_text("[data-testid=totals]", "1 Dienst");
    w.press("y", "KeyY", &json!({"ctrlKey": true}));
    w.wait_text("[data-testid=notes]", "Wiederhergestellt");
    w.wait_text("[data-testid=totals]", "2 Dienste");
    w.close_window();

    // the history ends with the session
    let w = driver.session();
    w.wait_text("[data-testid=totals]", "2 Dienste");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(w.eval(undo_off), "aus");
    w.close_window();
}

/// Pretend the rows were created `days` days ago: change the local working copy while the app is closed and
/// mark it as changed, so the next start publishes it like any change.
fn backdate(home: &Home, days: i64) {
    let state = home.path().join("state");
    let conn = rusqlite::Connection::open(state.join("working.sqlite")).unwrap();
    let modifier = format!("-{days} days");
    for table in ["service", "payment", "pay_request"] {
        conn.execute(
            &format!("UPDATE {table} SET created_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)"),
            [&modifier],
        )
        .unwrap();
    }
    let file = state.join("state.json");
    let mut json: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    json["dirty"] = json!(true);
    std::fs::write(&file, json.to_string()).unwrap();
}

/// What concerns today is marked; what was entered in advance is collected on the overview until checked.
#[test]
fn today_and_what_has_arrived() {
    if !enabled() {
        return;
    }
    let today = Date::today();
    let home = home_with_data();
    let driver = Driver::start(&home, 4670);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    for (date, note) in [(today, "Heute"), (today.add_days(-2).unwrap(), "Vorgestern")] {
        w.type_and_leave("[data-testid=field-date]", &date.german());
        w.type_and_leave("[data-testid=field-note]", note);
        w.click("[data-testid=save]");
        w.wait_text("[data-testid=notes]", "gespeichert");
        w.wait_text("[data-testid=services]", note);
    }
    // entered today: "heute", but not "im Voraus erfasst"
    let row = w.wait_text("[data-testid=service-2].today", "heute");
    assert!(!row.contains("im Voraus"), "{row}");
    w.click("[data-testid=service-2] [data-testid=paid-today]");
    w.wait_text("[data-testid=notes]", "bezahlt");
    w.close_window();

    // as if all of it had been entered ten days ago; checked last five days ago
    backdate(&home, 10);
    std::fs::write(
        home.path().join("config/desktop.toml"),
        format!("reviewed_main = \"{}\"\n", today.add_days(-5).unwrap().iso()),
    )
    .unwrap();
    let w = driver.session();
    w.wait_text("[data-testid=service-2].today.was-ahead", "heute · im Voraus erfasst");
    w.screenshot("g4-services");
    w.click("[data-testid=nav-payments]");
    w.wait_text("[data-testid=payments] tr.today", "heute · im Voraus erfasst");
    w.click("[data-testid=nav-overview]");
    let panel = w.wait_text("[data-testid=arrived]", "stimmt alles?");
    assert!(
        panel.contains("Vorgestern") && panel.contains("Heute") && panel.contains("angekommen?"),
        "{panel}"
    );
    w.screenshot("g4-overview");
    // the service of the day before yesterday didn't take place
    w.click("[data-testid=arrived-service] [data-testid=arrived-cancelled]");
    w.wait_text("[data-testid=notes]", "(fiel aus)");
    let panel = w.wait_text("[data-testid=arrived]", "Heute");
    assert!(!panel.contains("Vorgestern"), "{panel}");
    w.click("[data-testid=arrived-ok]");
    let gone = "return document.querySelector('[data-testid=arrived]') ? 'da' : 'weg';";
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.eval(gone) != "weg" && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(w.eval(gone), "weg");
    w.close_window();
}

/// Several services ticked in the list: one request, one payment, deleted together (and back).
#[test]
fn several_services_at_once() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4660);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    for (date, note) in [
        ("6.9.2026", "Erntedank"),
        ("13.9.2026", "Jubiläum"),
        ("20.9.2026", "Probe"),
    ] {
        w.type_and_leave("[data-testid=field-date]", date);
        w.type_and_leave("[data-testid=field-note]", note);
        w.click("[data-testid=save]");
        w.wait_text("[data-testid=notes]", "gespeichert");
        w.wait_text("[data-testid=services]", note);
    }
    // Nr. 1 is paid already – it shows up as "kommt auf kein Formular"
    for n in [1, 2, 3] {
        w.click(&format!("[data-testid=service-{n}] [data-testid=pick]"));
    }
    w.wait_text("[data-testid=selection-bar]", "3 ausgewählt");
    assert!(w.text("[data-testid=selection-bar]").contains("60,00"));
    w.screenshot("g3-selection");
    w.click("[data-testid=selection-request]");
    w.wait_text("[data-testid=chosen-services]", "3 Dienste");
    w.wait_text("[data-testid=excluded]", "bereits bezahlt");
    let group = w.wait_text("[data-testid=select-group]", "Q3/2026");
    assert!(group.contains("2 Dienste"), "{group}");
    w.wait_text("[data-testid=preview]", "Vorschau (2 Dienste)");
    w.screenshot("g3-request");
    w.click("[data-testid=manual]");
    w.wait_text("[data-testid=notes]", "2 Dienste als angefordert markiert");

    // pay both from the list
    w.click("[data-testid=nav-services]");
    w.click("[data-testid=service-2] [data-testid=pick]");
    w.click("[data-testid=service-3] [data-testid=pick]");
    w.click("[data-testid=selection-payment]");
    w.wait_text("[data-testid=save-payment]", "(2 Dienste)");
    w.click("[data-testid=save-payment]");
    w.wait_text("[data-testid=notes]", "Zahlung über 40,00 € für 2 Dienst(e) erfasst.");

    // delete two together, then undo
    w.click("[data-testid=nav-services]");
    w.click("[data-testid=select-all]");
    w.wait_text("[data-testid=selection-bar]", "4 ausgewählt");
    w.click("[data-testid=select-all]");
    w.click("[data-testid=service-4] [data-testid=pick]");
    w.click("[data-testid=service-3] [data-testid=pick]");
    w.click("[data-testid=selection-delete]");
    w.wait_text("[data-testid=notes]", "2 Dienst(e) gelöscht: Nr. 3, 4.");
    w.wait_text("[data-testid=totals]", "2 Dienste");
    w.click("[data-testid=undo]");
    w.wait_text("[data-testid=notes]", "2 Dienst(e) wiederhergestellt.");
    w.wait_text("[data-testid=totals]", "4 Dienste");
    w.close_window();
}

/// The menu as buttons, the keyboard shortcuts, full screen and the "paid" button.
#[test]
fn keyboard_and_menu() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4650);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    let current = "return document.querySelector('header [aria-current=page]')?.dataset.testid ?? '';";
    assert_eq!(w.eval(current), "nav-services");
    // the paid button says what it does
    w.wait_text("[data-testid=services]", "Beispielzeile");
    assert_eq!(
        w.eval("return document.querySelectorAll('[data-testid=paid-today]').length.toString();"),
        "0"
    );

    // Alt+1: overview; Ctrl+N: back to a new service with the cursor in the date field
    w.press("1", "Digit1", &json!({"altKey": true}));
    w.wait_text("[data-testid=countdown]", "Quartal");
    assert_eq!(w.eval(current), "nav-overview");
    w.screenshot("g2-menu");
    w.press("n", "KeyN", &json!({"ctrlKey": true}));
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    let focused = "return document.activeElement?.dataset.testid ?? '';";
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.eval(focused) != "field-date" && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(w.eval(focused), "field-date");

    // Ctrl+S saves the form with the cursor in it; then an unpaid service has the button
    w.fill("[data-testid=field-date]", "3.12.2026");
    w.press("s", "KeyS", &json!({"ctrlKey": true}));
    w.wait_text("[data-testid=notes]", "gespeichert");
    let button = w.wait_text(
        "[data-testid=service-2] [data-testid=paid-today]",
        "Als bezahlt markieren",
    );
    assert_eq!(button, "Als bezahlt markieren");
    w.screenshot("g2-services");

    // F1: help for the page; Ctrl+Plus: larger text, Ctrl+0: normal again
    w.press("F1", "F1", &json!({}));
    w.wait_text("[data-testid=help-keys]", "Tastenkürzel");
    let size = "return getComputedStyle(document.documentElement).getPropertyValue('--pico-font-size').trim();";
    w.press("+", "BracketRight", &json!({"ctrlKey": true}));
    assert_eq!(w.eval(size), "110%");
    w.press("0", "Digit0", &json!({"ctrlKey": true}));
    assert_eq!(w.eval(size), "100%");

    // F11: full screen and back (the window may do it)
    let fullscreen = "const done = arguments[arguments.length - 1]; \
                      window.__TAURI_INTERNALS__.invoke('plugin:window|is_fullscreen', { label: 'main' }).then(done, e => done('error: ' + e));";
    w.press("F11", "F11", &json!({}));
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.eval_async(fullscreen) != json!(true) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(w.eval_async(fullscreen), json!(true));
    w.press("F11", "F11", &json!({}));
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.eval_async(fullscreen) != json!(false) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(w.eval_async(fullscreen), json!(false));
    assert!(!w.content("main").contains("Fehler"), "{}", w.content("main"));
    w.close_window();
    // the window state is remembered for the next start
    let file = home.path().join("config/desktop.toml");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut prefs = String::new();
    while !prefs.contains("window = ") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
        prefs = std::fs::read_to_string(&file).unwrap_or_default();
    }
    assert!(prefs.contains("window = "), "{prefs}");
}

/// Everything in advance (dates relative to today; recorded "on paper", so no form files are needed).
#[test]
fn in_advance() {
    if !enabled() {
        return;
    }
    let today = Date::today();
    let (year, quarter) = quarters::quarter_of(today);
    let quarter_end = quarters::quarter_bounds(year, quarter).unwrap().1;
    let label = quarters::quarter_label(year, quarter);
    let later = today.add_days(200).unwrap();
    let home = home_with_data();
    let driver = Driver::start(&home, 4640);
    let w = driver.session();

    // a service at the end of the running quarter and one far ahead
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    for (date, note) in [(quarter_end, "Quartalsende"), (later, "Später")] {
        w.type_and_leave("[data-testid=field-date]", &date.german());
        w.type_and_leave("[data-testid=field-note]", note);
        w.click("[data-testid=save]");
        w.wait_text("[data-testid=notes]", "gespeichert");
        w.wait_text("[data-testid=services]", &date.german());
    }
    w.wait_text("[data-testid=service-3].ahead", "im Voraus");
    assert!(!w.text("[data-testid=service-1]").contains("im Voraus"));
    w.script(
        "document.querySelector('[data-testid=services]').scrollIntoView(); return true;",
        &[],
    );
    w.screenshot("g1-services");

    // regularly too early; the hint switches the option on
    w.click("[data-testid=nav-requests]");
    w.click("[data-testid=new-request]");
    w.wait_text("[data-testid=blocked]", "noch nicht vorbei");
    w.click("[data-testid=advance-hint]");
    w.wait_text("[data-testid=select-group]", "im Voraus");
    // only the running quarter is ticked, not the later one
    w.wait_text("[data-testid=preview]", "Vorschau (1 Dienst)");
    w.screenshot("g1-request-select");
    w.click("[data-testid=preview]");
    let form = w.wait_text("[data-testid=preview-form]", "Im Voraus");
    assert!(form.contains(&label) && form.contains("Quartalsformular"), "{form}");
    w.screenshot("g1-request-preview");

    // the same from the overview, then record it
    w.click("[data-testid=nav-overview]");
    w.wait_text("[data-testid=countdown]", "im Voraus erstellen");
    w.click("[data-testid=create-ahead]");
    w.wait_text("[data-testid=select-group]", &label);
    w.click("[data-testid=manual]");
    w.wait_text("[data-testid=notes]", "als angefordert markiert");
    w.wait_text("[data-testid=requests] tr.ahead", "im Voraus");
    w.script("document.documentElement.dataset.theme = 'light'; return true;", &[]);
    w.screenshot("g1-requests");
    w.click("[data-testid=requests] tr.ahead button.count");
    w.wait_text("[data-testid=request-ahead]", "Im Voraus erstellt");
    w.screenshot("g1-request");

    // a payment that comes later, for a service not held yet
    w.click("[data-testid=nav-payments]");
    w.click("[data-testid=new-payment]");
    w.click("[data-testid=include-open]");
    w.click("[data-testid=pick-3]");
    w.screenshot("g1-payment-new");
    w.type_and_leave("[data-testid=field-received_on]", &today.add_days(30).unwrap().german());
    w.click("[data-testid=save-payment]");
    w.wait_text("[data-testid=notes]", "Im Voraus erfasst");
    w.wait_text("[data-testid=payments] tr.ahead", "im Voraus");
    w.screenshot("g1-payments");
    w.click("[data-testid=nav-overview]");
    w.choose("[data-testid=overview-year]", "Alle Jahre");
    w.wait_text("[data-testid=ahead-count]", "im Voraus");
    w.screenshot("g1-overview");
    w.close_window();
}

/// Files below `dir` (recursively) with the given extension.
fn files_with_extension(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_with_extension(&path, extension));
        } else if path.extension().is_some_and(|e| e == extension) {
            found.push(path);
        }
    }
    found
}

#[test]
fn overview_settings_checkouts_restore() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    write_profile(&home);
    let driver = Driver::start(&home, 4580);
    let w = driver.session();

    // a service of Q3/2026: the quarter is over and its deadline has passed
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    w.type_and_leave("[data-testid=field-date]", "6.9.2026");
    w.type_and_leave("[data-testid=field-note]", "Erntedank");
    w.click("[data-testid=save]");
    w.wait_text("[data-testid=notes]", "gespeichert");
    w.wait_text("[data-testid=quarter-overdue]", "Q3/2026");
    // running count (decision D4): chronological over what is shown – after the sample service of 2025 (Nr. 1)
    // this one is the 2nd; the fixed number appears on hover
    let count = || {
        w.eval(
            "const c = document.querySelector('[data-testid=service-2] .count'); return c.textContent + '|' + c.title;",
        )
    };
    assert_eq!(count(), "2|Nr. 2");

    // overview
    w.click("[data-testid=nav-overview]");
    let countdown = w.wait_text("[data-testid=countdown]", "Das laufende Quartal");
    assert!(countdown.contains("Q3/2026 (überfällig)"), "{countdown}");
    let per_year = w.wait_text("[data-testid=per-year]", "2026");
    assert!(per_year.contains("20,00 €"), "{per_year}");
    w.screenshot("c4-overview");
    // a venue of the overview → its services
    w.click("[data-testid=per-venue] tbody button");
    let filters = w.wait_text("[data-testid=filters]", "Zurücksetzen");
    assert!(filters.contains("2026"), "{filters}");
    let services = w.content("[data-testid=services]");
    assert!(services.contains("Erntedank"), "{services}");
    // only 2026 shown: now it's the 1st
    assert_eq!(count(), "1|Nr. 2");

    // settings: a wrong file name pattern is refused, then saved
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-settings]");
    w.fill("[data-testid=field-filename_month]", "{Unsinn}");
    w.click("[data-testid=save-settings]");
    w.wait_text("[data-testid=settings-form]", "muss auf .xlsx enden");
    w.fill(
        "[data-testid=field-filename_month]",
        "{surname}_{payer_short}_{year}_{month}.xlsx",
    );
    w.fill("[data-testid=field-activity]", "Organist:in");
    w.click("[data-testid=save-settings]");
    w.wait_text("[data-testid=notes]", "Einstellungen gespeichert.");
    w.screenshot("c4-settings");

    // a full check-out, then its detail
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-checkouts]");
    w.click("[data-testid=checkout-full]");
    w.wait_text("[data-testid=notes]", "Check-out Nr. 1 (vollständig");
    w.wait_text("[data-testid=checkout-created]", "PDF erstellt");
    let checkouts = home.path().join("Daten/checkouts");
    assert_eq!(files_with_extension(&checkouts, "pdf").len(), 1);
    let json = files_with_extension(&checkouts, "json");
    assert_eq!(json.len(), 1);
    w.screenshot("c4-checkouts");
    w.click("[data-testid=open-checkout]");
    let items = w.content("[data-testid=checkout-items]");
    assert!(items.contains("Erntedank"), "{items}");

    // change the service, then take the check-out's state back
    w.click("[data-testid=nav-services]");
    w.click("[data-testid=service-2] button");
    w.type_and_leave("[data-testid=field-fee]", "25");
    w.click("[data-testid=save-edit]");
    w.wait_text("[data-testid=notes]", "gespeichert");
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-import]");
    w.fill("[data-testid=restore-path]", json[0].to_str().unwrap());
    w.click("[data-testid=restore-add]");
    w.click("[data-testid=restore-check]");
    let result = w.wait_text("[data-testid=restore-result]", "Abweichungen (1)");
    assert!(result.contains("Dienst Nr. 2"), "{result}");
    w.screenshot("c4-restore");
    w.click("[data-testid=restore-result] input[type=radio]:not(:checked)");
    w.click("[data-testid=restore-apply]");
    w.wait_text("[data-testid=notes]", "Wiederhergestellt aus Check-out Nr. 1");
    let row = w.wait_text("[data-testid=service-2]", "20,00 €");
    assert!(!row.contains("25,00"), "{row}");

    // sync status
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-sync]");
    let info = w.wait_text("[data-testid=sync-info]", "Laptop");
    assert!(info.contains("erreichbar"), "{info}");
    w.click("[data-testid=sync-now]");
    w.wait_text("[data-testid=notes]", "Synchronisiert.");
}

#[test]
fn theme_and_help() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    fake_1x(&home); // a test installation (own settings folder) must not offer to remove the 1.x in daily use
    let driver = Driver::start(&home, 4590);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-settings]");
    w.wait_text("[data-testid=theme]", "Darstellung");
    assert_eq!(
        w.eval("return String(!!document.querySelector('[data-testid=legacy-hint]'));"),
        "false"
    );

    // theme of this device: light, stored next to the 1.x configuration, then back to automatic
    let wait_theme = |expected: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let theme = w.eval("return document.documentElement.dataset.theme || 'auto';");
            if theme == expected || Instant::now() > deadline {
                assert_eq!(theme, expected);
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    w.click("[data-testid=theme-light]");
    wait_theme("light");
    let stored = std::fs::read_to_string(home.path().join("config/desktop.toml")).unwrap();
    assert!(stored.contains("theme = \"light\""), "{stored}");
    w.screenshot("c5-light-settings");
    w.click("[data-testid=nav-overview]");
    w.wait_text("[data-testid=countdown]", "Das laufende Quartal");
    w.screenshot("c5-light-overview");
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-settings]");
    w.click("[data-testid=theme-auto]");
    wait_theme("auto");
    assert!(
        std::fs::read_to_string(home.path().join("config/desktop.toml"))
            .unwrap()
            .contains("\"auto\"")
    );

    // help: from the import page to the CSV guide, from the footer to the banners
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-import]");
    w.click("[data-testid=help-csv-link]");
    w.wait_text("[data-testid=help-csv]", "services.csv");
    w.screenshot("c6-help-csv");
    w.click("[data-testid=footer-help]");
    let banners = w.wait_text("[data-testid=help-banners]", "Überfällig");
    assert!(banners.contains("Nur-Lese-Modus"), "{banners}");
}

#[test]
fn payer_contacts() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    let driver = Driver::start(&home, 4600);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    w.click("[data-testid=nav-catalog]");
    w.click("[data-testid=payer-Eidenberg] [data-testid=edit-payer]");
    w.wait_text("[data-testid=contact]", "Kontakt");
    w.fill("[data-testid=field-contact_person]", "Muster Maria");
    w.fill("[data-testid=field-phone]", "0732 000000");
    // (U+E007 is WebDriver's Enter key: a plain \n is dropped when typing)
    w.fill("[data-testid=field-address]", "Kirchenplatz 1\u{E007}4000 Musterort");
    // a wrong address is refused at the field, a list of two is tidied
    w.fill("[data-testid=field-email]", "pfarre@beispiel");
    w.click("[data-testid=save-payer]");
    w.wait_text("#email-help", "gültige E-Mail-Adressen");
    w.fill("[data-testid=field-email]", "pfarre@beispiel.at; kanzlei@beispiel.at");
    w.click("[data-testid=save-payer]");
    w.wait_text("[data-testid=notes]", "Zahler „Eidenberg“ gespeichert.");
    let row = w.wait_text("[data-testid=payer-Eidenberg]", "Muster Maria");
    assert!(
        row.contains("pfarre@beispiel.at, kanzlei@beispiel.at") && row.contains("0732 000000"),
        "{row}"
    );
    let link = w.eval("return document.querySelector('[data-testid=payer-Eidenberg] [data-testid=email-link]').href;");
    assert_eq!(link, "mailto:pfarre%40beispiel.at");
    w.screenshot("d2-payers");
    // kept when editing again
    w.click("[data-testid=payer-Eidenberg] [data-testid=edit-payer]");
    w.wait_text("[data-testid=contact]", "Kontakt");
    let address = w.eval("return document.querySelector('[data-testid=field-address]').value;");
    assert_eq!(address, "Kirchenplatz 1\n4000 Musterort");
    w.screenshot("d2-payer-edit");
}

/// Two services of Q3/2026 and the quarterly form for them; ends on the "Erzeugt" step.
fn generate_q3_request(w: &Session<'_>) {
    w.click("[data-testid=nav-services]");
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    for (date, note) in [("6.9.2026", "Erntedank"), ("13.9.2026", "Jubiläum")] {
        w.type_and_leave("[data-testid=field-date]", date);
        w.type_and_leave("[data-testid=field-note]", note);
        w.click("[data-testid=save]");
        w.wait_text("[data-testid=notes]", "gespeichert");
    }
    w.click("[data-testid=nav-requests]");
    w.click("[data-testid=new-request]");
    w.wait_text("[data-testid=select-group]", "Q3/2026");
    w.click("[data-testid=preview]");
    w.wait_text("[data-testid=preview-form]", ".xlsx");
    w.click("[data-testid=generate]");
    w.wait_text("[data-testid=created]", "Entwurf");
}

fn value(w: &Session<'_>, selector: &str) -> String {
    w.find(selector);
    w.eval(&format!("return document.querySelector('{selector}').value;"))
}

#[test]
fn mail_to_payer() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    if !install_forms(&home) {
        return;
    }
    write_profile(&home);
    let driver = Driver::start(&home, 4610);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    w.click("[data-testid=nav-catalog]");
    w.click("[data-testid=payer-Eidenberg] [data-testid=edit-payer]");
    w.fill("[data-testid=field-email]", "pfarre@beispiel.at");
    w.click("[data-testid=save-payer]");
    w.wait_text("[data-testid=notes]", "gespeichert");
    generate_q3_request(&w);

    // right after generating: one mail per payer, with the default subject and text
    w.wait_text("[data-testid=mail-created]", "E-Mail an Eidenberg");
    w.click("[data-testid=mail-created]");
    w.wait_text("[data-testid=mail-dialog]", "E-Mail an Eidenberg");
    assert_eq!(value(&w, "[data-testid=mail-to]"), "pfarre@beispiel.at");
    assert_eq!(
        value(&w, "[data-testid=mail-subject]"),
        "Muster - Freiwilligenpauschale - Eidenberg - Q3/2026"
    );
    let body = value(&w, "[data-testid=mail-body]");
    assert!(
        body.contains("anbei das Quartalsformular für Q3/2026 (Pfarrteilgemeinde Eidenberg)")
            && body.ends_with("Maria Muster"),
        "{body}"
    );
    w.find("[data-testid=mail-folder]");
    w.screenshot("d3-mail");
    w.click("[data-testid=mail-presets] button:nth-of-type(2)");
    assert_eq!(
        value(&w, "[data-testid=mail-subject]"),
        "Freiwilligenpauschale Q3/2026 – Maria Muster"
    );
    w.click("[data-testid=mail-dialog] .close-x");

    // an own preset (a wrong one is refused), made the default
    w.click("[data-testid=nav-more]");
    w.click("[data-testid=nav-settings]");
    w.fill("[data-testid=new-subject]", "{payer_short} {nope}");
    w.click("[data-testid=add-subject]");
    w.click("[data-testid=save-settings]");
    w.wait_text("[data-testid=mail-settings]", "Unbekannter Platzhalter {nope}");
    w.click(r#"[data-pattern="{payer_short} {nope}"] .link"#);
    w.fill("[data-testid=new-subject]", "{payer_short} {period}");
    w.click("[data-testid=add-subject]");
    w.click(r#"[data-pattern="{payer_short} {period}"] input[type=radio]"#);
    w.click("[data-testid=save-settings]");
    w.wait_text("[data-testid=notes]", "Einstellungen gespeichert.");
    w.screenshot("d3-settings");

    // on the request itself
    w.click("[data-testid=nav-requests]");
    w.click("[data-testid=requests] tbody tr:first-child .count");
    w.click("[data-testid=mail-payer]");
    w.wait_text("[data-testid=mail-dialog]", "E-Mail an Eidenberg");
    let deadline = Instant::now() + Duration::from_secs(5);
    while value(&w, "[data-testid=mail-subject]").is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(value(&w, "[data-testid=mail-subject]"), "Eidenberg Q3/2026");
}

#[test]
fn form_templates_are_added_by_the_user() {
    if !enabled() {
        return;
    }
    let home = home_with_data();
    write_profile(&home);
    let driver = Driver::start(&home, 4620);
    let w = driver.session();
    w.wait_text("[data-testid=entry]", "Neuer Dienst");
    w.type_and_leave("[data-testid=field-date]", "6.9.2026");
    w.click("[data-testid=save]");
    w.wait_text("[data-testid=notes]", "gespeichert");

    // without the diocese's forms: the preview says so and nothing can be generated
    w.click("[data-testid=nav-requests]");
    w.click("[data-testid=new-request]");
    w.wait_text("[data-testid=select-group]", "Q3/2026");
    w.click("[data-testid=preview]");
    w.wait_text("[data-testid=missing-templates]", "Quartals");
    let disabled = w.eval("return String(document.querySelector('[data-testid=generate]').disabled);");
    assert_eq!(disabled, "true");
    w.click("[data-testid=missing-templates] button");
    let list = w.wait_text("[data-testid=template-list]", "fehlt");
    assert!(!list.contains("vorhanden"), "{list}");
    // a file that is no form is refused
    let other = home.path().join("anderes.xlsx");
    std::fs::write(&other, b"kein Formular").unwrap();
    w.fill("[data-testid=template-path]", other.to_str().unwrap());
    w.click("[data-testid=template-add]");
    w.wait_text("[data-testid=notes]", "keine unterstützte Fassung");

    // the real forms, under any name: recognised and put into the data folder
    let Some(files) = local_form_files() else { return };
    for (i, f) in files.iter().enumerate() {
        let download = home.path().join(format!("Download ({i}).xlsx"));
        std::fs::copy(f, &download).unwrap();
        w.fill("[data-testid=template-path]", download.to_str().unwrap());
        w.click("[data-testid=template-add]");
        w.wait_text("[data-testid=notes]", "Formularvorlage hinzugefügt");
    }
    let list = w.wait_text("[data-testid=template-list]", "vorhanden");
    assert!(!list.contains("fehlt"), "{list}");
    assert!(home.path().join("Daten/vorlagen/linz_kfp_q_v1.xlsx").is_file());
    w.screenshot("templates");

    // now the form can be generated
    w.click("[data-testid=nav-requests]");
    w.click("[data-testid=new-request]");
    w.click("[data-testid=preview]");
    w.wait_text("[data-testid=preview-form]", ".xlsx");
    w.click("[data-testid=generate]");
    w.wait_text("[data-testid=created]", "Entwurf");
}

/// A Dienstwerk 1.x as `dienstwerk launcher install` and `uv tool install` leave it.
fn fake_1x(home: &Home) -> Vec<PathBuf> {
    let data = home.path().join("xdg-data");
    let entry = data.join("applications/dienstwerk.desktop");
    let icon = data.join("icons/hicolor/scalable/apps/dienstwerk.svg");
    for (path, text) in [
        (
            &entry,
            "[Desktop Entry]\nName=Dienstwerk\nExec=\"/x/uv/tools/dienstwerk/bin/dienstwerk\" serve\n",
        ),
        (&icon, "<svg/>"),
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::create_dir_all(data.join("uv/tools/dienstwerk/bin")).unwrap();
    vec![entry, icon]
}

#[test]
fn switching_from_1x_offers_to_remove_the_old_launcher() {
    if !enabled() {
        return;
    }
    // a real installation: settings in ~/.config/dienstwerk (here XDG_CONFIG_HOME), the 1.x launcher still there
    let home = Home::xdg_only();
    home.cli(&["init", "Daten", "--new", "--device-name", "Laptop"]);
    let launcher = fake_1x(&home);
    let driver = Driver::start(&home, 4630);
    let w = driver.session();
    let hint = w.wait_text(
        "[data-testid=legacy-hint]",
        "Dienstwerk 1 ist auf diesem Gerät noch eingerichtet",
    );
    assert!(
        hint.contains("uv tool uninstall dienstwerk") && hint.contains("Alten Starter entfernen"),
        "{hint}"
    );
    w.screenshot("f1-legacy-hint");
    w.click("[data-testid=remove-legacy-launcher]");
    w.wait_text("[data-testid=notes]", "Der Starter von Dienstwerk 1 ist entfernt");
    assert!(launcher.iter().all(|p| !p.exists()), "launcher files left");
    let hint = w.wait_text("[data-testid=legacy-hint]", "uv tool uninstall");
    assert!(!hint.contains("Alten Starter entfernen"), "{hint}");
    // "Nicht mehr anzeigen" is remembered in desktop.toml
    w.click("[data-testid=dismiss-legacy-hint]");
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.eval("return String(!!document.querySelector('[data-testid=legacy-hint]'));") == "true" {
        assert!(Instant::now() < deadline, "hint still shown");
        std::thread::sleep(Duration::from_millis(200));
    }
    let prefs = std::fs::read_to_string(home.path().join("xdg-config/dienstwerk/desktop.toml")).unwrap();
    assert!(prefs.contains("legacy_hint = \"dismissed\""), "{prefs}");
}
