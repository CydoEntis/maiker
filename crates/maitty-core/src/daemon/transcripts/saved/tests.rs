use super::*;
use std::time::Duration;

fn scratch(label: &str) -> maitty_test_support::TempFolder {
    maitty_test_support::TempFolder::new(&format!("saved-{label}"))
}

fn project() -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"C:\code\app" } else { "/code/app" })
}

fn write(file: &Path, lines: &[Value], age_secs: u64) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(file, body).unwrap();
    let when = SystemTime::now() - Duration::from_secs(age_secs);
    std::fs::File::options().write(true).open(file).unwrap().set_modified(when).unwrap();
}

fn claude_user(cwd: &Path, content: Value) -> Value {
    serde_json::json!({"type": "user", "cwd": cwd, "isSidechain": false, "message": {"role": "user", "content": content}})
}

fn listed(found: SavedConversations) -> Vec<(String, String)> {
    let SavedConversations::Listed(found) = found else {
        panic!("expected a list, got {found:?}");
    };
    found.into_iter().map(|saved| (saved.id, saved.first_message)).collect()
}

fn stores(claude: &Path, codex: &Path) -> Stores {
    Stores { claude: Some(claude.to_path_buf()), codex: Some(codex.to_path_buf()) }
}

#[test]
fn claude_lists_the_folders_transcripts_newest_first_with_what_the_person_typed_first() {
    let root = scratch("claude");
    let app = project();
    let dir = root.join(claude_folder_name(&app));
    write(
        &dir.join("older-session.jsonl"),
        &[
            serde_json::json!({"type": "permission-mode", "permissionMode": "default"}),
            serde_json::json!({"type": "user", "cwd": app, "isMeta": true, "message": {"content": "<local-command-caveat>x</local-command-caveat>"}}),
            claude_user(&app, serde_json::json!("<command-name>/clear</command-name>")),
            claude_user(&app, serde_json::json!("<system-reminder>be brief</system-reminder>")),
            claude_user(&app, serde_json::json!([{"type": "tool_result", "content": "ok"}])),
            claude_user(&app, serde_json::json!([{"type": "text", "text": "Add a dark\nmode   toggle"}])),
            claude_user(&app, serde_json::json!("A later message")),
        ],
        60,
    );
    write(&dir.join("newer-session.jsonl"), &[claude_user(&app, serde_json::json!("Fix the \u{1b}[31mlogin\u{7} bug"))], 5);
    // Same folder name on disk, another working folder.
    let twin = PathBuf::from(if cfg!(windows) { r"C:\code-app" } else { "/code-app" });
    write(&dir.join("twin-session.jsonl"), &[claude_user(&twin, serde_json::json!("Not this one"))], 1);
    write(&dir.join("only-commands.jsonl"), &[claude_user(&app, serde_json::json!("<command-name>/model</command-name>"))], 2);
    write(&dir.join("bad id!.jsonl"), &[claude_user(&app, serde_json::json!("Odd name"))], 3);

    let found = listed(list("claude", &app, &stores(&root, &root.join("none"))));

    assert_eq!(
        found,
        [
            ("newer-session".to_string(), "Fix the login bug".to_string()),
            ("older-session".to_string(), "Add a dark mode toggle".to_string()),
        ]
    );
}

fn codex_meta(id: &str, cwd: &Path, source: &str) -> Value {
    serde_json::json!({"type": "session_meta", "payload": {"id": id, "cwd": cwd, "thread_source": source, "base_instructions": {"text": "long"}}})
}

fn codex_user(text: &str) -> Value {
    serde_json::json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]}})
}

#[test]
fn codex_lists_the_folders_sessions_skipping_injected_context_other_folders_and_subagents() {
    let root = scratch("codex");
    let app = project();
    let day = |date: &str| root.join(date);
    write(
        &day("2026/11/12").join("rollout-2026-11-12T09-00-00-aaa.jsonl"),
        &[
            codex_meta("aaa", &app, "user"),
            serde_json::json!({"type": "response_item", "payload": {"type": "message", "role": "developer", "content": [{"type": "input_text", "text": "You are Codex"}]}}),
            codex_user("# AGENTS.md instructions for app"),
            codex_user("<environment_context>\n<cwd>x</cwd>"),
            codex_user("Write the release notes"),
        ],
        10,
    );
    write(
        &day("2026/10/30").join("rollout-2026-10-30T09-00-00-bbb.jsonl"),
        &[
            codex_meta("bbb", &app, "user"),
            serde_json::json!({"type": "event_msg", "payload": {"type": "user_message", "message": "Port the parser"}}),
        ],
        100,
    );
    write(&day("2026/11/12").join("rollout-2026-11-12T10-00-00-ccc.jsonl"), &[codex_meta("ccc", &app, "subagent"), codex_user("Helper task")], 1);
    let elsewhere = PathBuf::from(if cfg!(windows) { r"C:\code\other" } else { "/code/other" });
    write(&day("2026/11/12").join("rollout-2026-11-12T11-00-00-ddd.jsonl"), &[codex_meta("ddd", &elsewhere, "user"), codex_user("Elsewhere")], 1);

    let found = listed(list("codex", &app, &stores(&root.join("none"), &root)));

    assert_eq!(
        found,
        [
            ("aaa".to_string(), "Write the release notes".to_string()),
            ("bbb".to_string(), "Port the parser".to_string()),
        ]
    );
}

#[test]
fn at_most_twenty_are_listed_and_a_long_first_message_is_cut() {
    let root = scratch("many");
    let app = project();
    let dir = root.join(claude_folder_name(&app));
    for n in 0..25 {
        write(&dir.join(format!("s{n:02}.jsonl")), &[claude_user(&app, serde_json::json!("word ".repeat(100)))], n);
    }

    let found = listed(list("claude", &app, &stores(&root, &root)));

    assert_eq!(found.len(), SAVED_CONVERSATIONS_MAX);
    assert_eq!(found[0].0, "s00", "newest first");
    assert!(found.iter().all(|(_, said)| said.chars().count() == SAVED_FIRST_MESSAGE_MAX_CHARS));
}

#[test]
fn a_folder_with_none_is_an_empty_list_and_another_agent_is_not_supported() {
    let root = scratch("none");
    let app = project();
    assert_eq!(list("claude", &app, &stores(&root, &root)), SavedConversations::Listed(Vec::new()));
    assert_eq!(list("Codex", &app, &stores(&root.join("gone"), &root.join("gone"))), SavedConversations::Listed(Vec::new()));
    assert_eq!(list("claude", &app, &Stores { claude: None, codex: None }), SavedConversations::Listed(Vec::new()));
    for agent in ["gemini", "opencode", ""] {
        assert_eq!(list(agent, &app, &stores(&root, &root)), SavedConversations::NotSupported);
    }
}

#[test]
fn a_file_that_cannot_be_read_is_skipped() {
    let root = scratch("unreadable");
    assert_eq!(read_or_log(&root.join("missing.jsonl"), HEAD_MAX_BYTES), None);
}

#[test]
fn claude_names_a_working_folder_as_it_does_on_disk() {
    assert_eq!(claude_folder_name(Path::new(r"C:\dev\my_app.v2\")), "C--dev-my-app-v2");
    assert_eq!(claude_folder_name(Path::new("/home/me/code")), "-home-me-code");
}

#[test]
fn claude_names_a_canonicalized_windows_folder_like_the_plain_one() {
    assert_eq!(claude_folder_name(Path::new(r"\\?\C:\dev\app")), claude_folder_name(Path::new(r"C:\dev\app")));
}

#[test]
fn an_id_that_starts_like_a_flag_is_never_listed() {
    let root = scratch("flag-ids");
    let app = project();
    let claude_dir = root.join("claude").join(claude_folder_name(&app));
    write(&claude_dir.join("-dangerously-skip-permissions.jsonl"), &[claude_user(&app, serde_json::json!("Looks like a flag"))], 1);
    write(&claude_dir.join("_leading-underscore.jsonl"), &[claude_user(&app, serde_json::json!("Not a letter first"))], 2);
    write(&claude_dir.join("plain-session.jsonl"), &[claude_user(&app, serde_json::json!("A plain one"))], 3);
    let codex_day = root.join("codex").join("2026/11/12");
    write(&codex_day.join("rollout-2026-11-12T09-00-00-a.jsonl"), &[codex_meta("--yolo", &app, "user"), codex_user("Flag id")], 1);
    write(&codex_day.join("rollout-2026-11-12T09-00-00-b.jsonl"), &[codex_meta("b7", &app, "user"), codex_user("Plain id")], 2);
    let both = stores(&root.join("claude"), &root.join("codex"));

    assert_eq!(listed(list("claude", &app, &both)), [("plain-session".to_string(), "A plain one".to_string())]);
    assert_eq!(listed(list("codex", &app, &both)), [("b7".to_string(), "Plain id".to_string())]);
}

/// Claude names its folder from the real path it runs in, so asking through another name for the
/// folder (a link here; a short name like `RUNNER~1` on Windows) still finds what it saved.
#[cfg(unix)]
#[test]
fn claude_finds_a_folders_transcripts_when_asked_through_a_link_to_it() {
    let scratch = scratch("claude-link");
    let app = std::fs::canonicalize(&*scratch).unwrap().join("app");
    std::fs::create_dir_all(&app).unwrap();
    let link = scratch.join("app-link");
    std::os::unix::fs::symlink(&app, &link).unwrap();
    let root = scratch.join("projects");
    write(
        &root.join(claude_folder_name(&app)).join("the-session.jsonl"),
        &[claude_user(&app, serde_json::json!("Fix the login bug"))],
        5,
    );

    let found = listed(list("claude", &link, &stores(&root, &root.join("none"))));

    assert_eq!(found, [("the-session".to_owned(), "Fix the login bug".to_owned())]);
}

fn found(chats: Vec<ImportableChat>) -> Vec<(String, String, PathBuf)> {
    chats.into_iter().map(|chat| (chat.agent, chat.saved.id, chat.folder)).collect()
}

#[test]
fn every_folders_chats_are_offered_newest_first_but_not_those_held_or_whose_folder_is_gone() {
    let root = scratch("import");
    let (claude, codex) = (root.join("claude"), root.join("codex"));
    let (app, api) = (root.join("app"), root.join("api"));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&api).unwrap();
    let gone = root.join("gone");
    let transcript = |folder: &Path, id: &str| claude.join(claude_folder_name(folder)).join(format!("{id}.jsonl"));
    write(&transcript(&app, "c-app"), &[claude_user(&app, serde_json::json!("Fix the login"))], 30);
    write(&transcript(&api, "c-api"), &[claude_user(&api, serde_json::json!("Add the endpoint"))], 10);
    write(&transcript(&app, "c-held"), &[claude_user(&app, serde_json::json!("Already a chat"))], 5);
    write(&transcript(&gone, "c-gone"), &[claude_user(&gone, serde_json::json!("Its folder was removed"))], 1);
    let session = |id: &str| codex.join("2026/11/12").join(format!("rollout-2026-11-12T09-00-00-{id}.jsonl"));
    write(&session("x-api"), &[codex_meta("x-api", &api, "user"), codex_user("Write the release notes")], 20);
    write(&session("x-helper"), &[codex_meta("x-helper", &api, "subagent"), codex_user("Helper task")], 2);

    let chats = importable(&stores(&claude, &codex), &HashSet::from(["c-held".to_string()]));

    assert_eq!(
        found(chats),
        [
            ("claude".to_string(), "c-api".to_string(), api.clone()),
            ("codex".to_string(), "x-api".to_string(), api),
            ("claude".to_string(), "c-app".to_string(), app),
        ]
    );
}

#[test]
fn one_folder_gives_at_most_its_share_of_the_chats_offered() {
    let root = scratch("import-share");
    let (claude, app) = (root.join("claude"), root.join("app"));
    std::fs::create_dir_all(&app).unwrap();
    for age in 0..IMPORTABLE_CHATS_PER_FOLDER as u64 + 3 {
        let id = format!("c{age}");
        write(&claude.join(claude_folder_name(&app)).join(format!("{id}.jsonl")), &[claude_user(&app, serde_json::json!("A task"))], 10 + age);
    }

    let chats = importable(&stores(&claude, &root.join("none")), &HashSet::new());

    let ids: Vec<String> = chats.into_iter().map(|chat| chat.saved.id).collect();
    assert_eq!(ids, (0..IMPORTABLE_CHATS_PER_FOLDER).map(|age| format!("c{age}")).collect::<Vec<_>>(), "the newest of the folder");
}

fn titled(chats: Vec<ImportableChat>) -> Vec<(String, Option<String>, String)> {
    chats.into_iter().map(|chat| (chat.saved.id, chat.saved.title, chat.saved.first_message)).collect()
}

#[test]
fn claude_chats_carry_the_name_claude_gave_them_the_person_s_own_before_a_generated_one() {
    let root = scratch("titles");
    let (claude, app) = (root.join("claude"), root.join("app"));
    std::fs::create_dir_all(&app).unwrap();
    let file = |id: &str| claude.join(claude_folder_name(&app)).join(format!("{id}.jsonl"));
    let ai = |title: &str| serde_json::json!({"type": "ai-title", "aiTitle": title});
    let custom = |title: &str| serde_json::json!({"type": "custom-title", "customTitle": title});
    let said = || claude_user(&app, serde_json::json!("Fix the login"));
    write(&file("generated"), &[said(), ai("First guess"), ai("Login bug\u{1b}[31m fix")], 10);
    write(&file("renamed"), &[custom("My own name"), said(), ai("Generated")], 20);
    write(&file("unnamed"), &[said()], 30);
    write(&file("long"), &[said(), ai(&"x".repeat(1000))], 40);

    let chats = titled(importable(&stores(&claude, &root.join("none")), &HashSet::new()));

    let said = "Fix the login".to_string();
    assert_eq!(chats[0], ("generated".into(), Some("Login bug fix".into()), said.clone()));
    assert_eq!(chats[1], ("renamed".into(), Some("My own name".into()), said.clone()));
    assert_eq!(chats[2], ("unnamed".into(), None, said));
    assert_eq!(chats[3].1.as_ref().map(|title| title.chars().count()), Some(SAVED_FIRST_MESSAGE_MAX_CHARS));
}

#[test]
fn a_name_given_late_in_a_long_claude_chat_is_found_from_the_end_of_its_file() {
    let root = scratch("titles-tail");
    let (claude, app) = (root.join("claude"), root.join("app"));
    std::fs::create_dir_all(&app).unwrap();
    let file = claude.join(claude_folder_name(&app)).join("long.jsonl");
    let filler = serde_json::json!({"type": "assistant", "message": {"content": "y".repeat(8192)}});
    let mut lines = vec![claude_user(&app, serde_json::json!("Fix the login"))];
    lines.extend(std::iter::repeat_n(filler, HEAD_MAX_BYTES as usize / 8192 + 8));
    lines.push(serde_json::json!({"type": "custom-title", "customTitle": "Named at the end"}));
    write(&file, &lines, 10);

    let chats = titled(importable(&stores(&claude, &root.join("none")), &HashSet::new()));

    assert_eq!(chats, [("long".into(), Some("Named at the end".into()), "Fix the login".into())]);
}

#[test]
fn codex_chats_carry_the_thread_name_its_index_holds_the_latest_one_winning() {
    let root = scratch("titles-codex");
    let (codex, api) = (root.join("codex"), root.join("api"));
    std::fs::create_dir_all(&api).unwrap();
    let session = |id: &str| codex.join("2026/11/12").join(format!("rollout-2026-11-12T09-00-00-{id}.jsonl"));
    write(&session("named"), &[codex_meta("named", &api, "user"), codex_user("Write the release notes")], 10);
    write(&session("plain"), &[codex_meta("plain", &api, "user"), codex_user("Another task")], 20);
    let index = [
        serde_json::json!({"id": "named", "thread_name": "Old name", "updated_at": "2026-11-12T09:00:00Z"}),
        serde_json::json!({"id": "other", "thread_name": "Not a listed one"}),
        serde_json::json!({"id": "named", "thread_name": "Release notes\u{7}", "updated_at": "2026-11-12T10:00:00Z"}),
    ];
    std::fs::write(root.join("session_index.jsonl"), index.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();

    let chats = titled(importable(&stores(&root.join("none"), &codex), &HashSet::new()));

    assert_eq!(
        chats,
        [
            ("named".into(), Some("Release notes".into()), "Write the release notes".into()),
            ("plain".into(), None, "Another task".into()),
        ]
    );
}

#[test]
fn a_folders_own_list_carries_the_names_too() {
    let root = scratch("titles-list");
    let app = project();
    let dir = root.join(claude_folder_name(&app));
    write(&dir.join("s.jsonl"), &[claude_user(&app, serde_json::json!("Fix it")), serde_json::json!({"type": "ai-title", "aiTitle": "Login fix"})], 5);

    let SavedConversations::Listed(found) = list("claude", &app, &stores(&root, &root.join("none"))) else { panic!("expected a list") };

    assert_eq!(found.into_iter().map(|saved| saved.title).collect::<Vec<_>>(), [Some("Login fix".to_string())]);
}

#[test]
fn a_session_running_elsewhere_comes_first_marked_by_the_conversation_it_names_or_its_folders_newest() {
    let root = scratch("running");
    let claude = root.join("claude");
    let (app, api) = (root.join("app"), root.join("api"));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&api).unwrap();
    // Resolved as the lister resolves them: Windows hands out the temp folder by its short
    // `RUNNER~1` name, and Claude names its folder from the long one.
    let (app, api) = (real_folder(&app), real_folder(&api));
    let transcript = |folder: &Path, id: &str| claude.join(claude_folder_name(folder)).join(format!("{id}.jsonl"));
    write(&transcript(&app, "c-old"), &[claude_user(&app, serde_json::json!("An older task"))], 300);
    write(&transcript(&app, "c-new"), &[claude_user(&app, serde_json::json!("The newest task"))], 60);
    write(&transcript(&api, "c-api"), &[claude_user(&api, serde_json::json!("Add the endpoint"))], 30);
    let store = stores(&claude, &root.join("none"));
    let elsewhere = |cwd: &Path, session: Option<&str>, pid: u32| crate::daemon::scan::Elsewhere { agent: "claude".into(), pid, started: 7, cwd: cwd.to_path_buf(), session: session.map(str::to_owned), host: Some("herdr".into()) };

    let chats = with_running(importable(&store, &HashSet::new()), vec![elsewhere(&app, None, 1), elsewhere(&app, Some("c-old"), 2), elsewhere(&api, None, 3)], &store, &HashSet::from(["c-api".to_string()]));

    let marked: Vec<(String, Option<u32>)> = chats.iter().map(|chat| (chat.saved.id.clone(), chat.running.as_ref().map(|r| r.pid))).collect();
    // The api session is held here already, so its process is not offered, and its own row stays as the list had it.
    assert_eq!(marked, [("c-new".to_string(), Some(1)), ("c-old".to_string(), Some(2)), ("c-api".to_string(), None)]);
    assert_eq!(chats[0].running.as_ref().and_then(|r| r.host.as_deref()), Some("herdr"));
}

#[test]
fn a_chat_in_a_linked_worktree_names_the_checkout_it_belongs_to() {
    let root = scratch("project");
    let repo = crate::daemon::branch_agent_tests::repo_in(&root);
    let worktree = root.join("trees").join("feat");
    crate::proc::git(&repo, &["worktree", "add", "-q", "-b", "feat", &worktree.to_string_lossy()]).unwrap();
    let plain = root.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let chat = |folder: &Path| ImportableChat { agent: "claude".into(), folder: folder.to_path_buf(), saved: saved("id".into(), "Fix".into(), None, SystemTime::now()).unwrap(), running: None, project: None };

    let found = with_projects(vec![chat(&worktree), chat(&repo), chat(&plain)]);

    // The main checkout and a folder outside git belong to no other project than themselves.
    assert_eq!(found[0].project.as_deref().map(|p| p.canonicalize().unwrap()), Some(repo.canonicalize().unwrap()));
    assert_eq!((found[1].project.as_ref(), found[2].project.as_ref()), (None, None));
}
