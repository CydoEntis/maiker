//! Whether the app would take the update a release is about to publish, asked of the updater it
//! ships, with its own key. `RELEASE_FILES` is the folder of the release's files (`release.yml`).
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use tauri_plugin_updater::{Update, UpdaterExt};

/// What every release carries. Other kinds of installer are checked when the release lists them.
const ALWAYS: [&str; 2] = ["windows-x86_64", "linux-x86_64"];
const APP_IMAGE: &str = "linux-x86_64";
const OLDER: &str = "0.0.1";
const MANIFEST: &str = "latest.json";

type Files = BTreeMap<String, Vec<u8>>;

/// Serves `files` by name on this computer until the test ends.
fn serve(listener: TcpListener, files: Files) {
    let files = Arc::new(files);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let files = files.clone();
            std::thread::spawn(move || {
                let _ = answer(stream, &files);
            });
        }
    });
}

fn answer(mut stream: TcpStream, files: &Files) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    while lines.next().transpose()?.is_some_and(|line| !line.is_empty()) {}
    let name = request.split(' ').nth(1).unwrap_or_default().trim_start_matches('/');
    let (status, body) = files.get(name).map_or(("404 Not Found", &[][..]), |body| ("200 OK", body));
    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
    stream.write_all(body)
}

fn file_name(url: &Value) -> String {
    url.as_str().unwrap().rsplit('/').next().unwrap().to_owned()
}

/// An older version of the app, with the app's own updater settings but `endpoint`.
fn older_app(app: &Value, endpoint: &str) -> tauri::App<tauri::test::MockRuntime> {
    let mut updater = app["plugins"]["updater"].clone();
    updater["endpoints"] = json!([endpoint]);
    updater["dangerousInsecureTransportProtocol"] = json!(true);
    let mut context = tauri::test::mock_context(tauri::test::noop_assets());
    context.package_info_mut().version = OLDER.parse().unwrap();
    context.config_mut().plugins.0.insert("updater".into(), updater);
    tauri::test::mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .unwrap()
}

/// What an install of kind `target` at `program` is offered.
fn offered(app: &tauri::App<tauri::test::MockRuntime>, target: &str, program: &Path) -> Option<Update> {
    let updater = app.updater_builder().target(target).executable_path(program).no_proxy().build().unwrap();
    tauri::async_runtime::block_on(updater.check()).unwrap_or_else(|error| panic!("{target}: {error}"))
}

fn download(update: &Update) -> Result<Vec<u8>, tauri_plugin_updater::Error> {
    tauri::async_runtime::block_on(update.download(|_, _| {}, || {}))
}

#[test]
#[ignore = "needs a release's files (RELEASE_FILES)"]
fn an_older_app_takes_the_release_and_refuses_one_that_was_changed() {
    let folder = PathBuf::from(std::env::var("RELEASE_FILES").expect("RELEASE_FILES names the release's files"));
    let app_settings: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(folder.join(MANIFEST)).unwrap()).unwrap();
    let version = manifest["version"].as_str().unwrap().to_owned();
    let asked = app_settings["plugins"]["updater"]["endpoints"][0].as_str().unwrap();
    let published = asked.replace(&format!("latest/download/{MANIFEST}"), &format!("download/v{version}"));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let here = format!("http://{}", listener.local_addr().unwrap());
    let mut files = Files::new();
    let mut kinds = BTreeMap::new();
    for (target, entry) in manifest["platforms"].as_object_mut().unwrap() {
        let name = file_name(&entry["url"]);
        assert_eq!(entry["url"], format!("{published}/{name}"), "{target} is offered from this release");
        let bytes = std::fs::read(folder.join(&name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        entry["url"] = json!(format!("{here}/{name}"));
        kinds.insert(target.clone(), name.clone());
        files.insert(name, bytes);
    }
    for target in ALWAYS {
        assert!(kinds.contains_key(target), "the release has no update for {target}");
    }
    let mut changed = manifest.clone();
    for (target, entry) in changed["platforms"].as_object_mut().unwrap() {
        entry["url"] = json!(format!("{here}/changed-{}", kinds[target]));
    }
    let mut served = files.clone();
    for (name, bytes) in &files {
        let mut bytes = bytes.clone();
        *bytes.last_mut().unwrap() ^= 1;
        served.insert(format!("changed-{name}"), bytes);
    }
    served.insert(MANIFEST.into(), serde_json::to_vec(&manifest).unwrap());
    served.insert("changed.json".into(), serde_json::to_vec(&changed).unwrap());
    serve(listener, served);

    let scratch = maitty_test_support::TempFolder::new("release-update");
    let program = scratch.path().join("Maiker.AppImage");
    std::fs::write(&program, "the older program").unwrap();

    let app = older_app(&app_settings, &format!("{here}/{MANIFEST}"));
    let tampered = older_app(&app_settings, &format!("{here}/changed.json"));
    for (target, name) in &kinds {
        let update = offered(&app, target, &program).unwrap_or_else(|| panic!("{target} is offered nothing"));
        assert_eq!(update.version, version);
        let bytes = download(&update).unwrap_or_else(|error| panic!("{target}: {error}"));
        assert_eq!(bytes, files[name], "{target}");
        let refused = offered(&tampered, target, &program).unwrap();
        assert!(download(&refused).is_err(), "{target}: a changed file was taken");
        if target == APP_IMAGE {
            update.install(&bytes).unwrap();
            assert!(std::fs::read(&program).unwrap() == files[name], "the AppImage was not replaced");
        }
    }
    println!("{version} is offered, verified and refused when changed: {kinds:?}");
}
