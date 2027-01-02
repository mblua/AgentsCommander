use super::super::{
    error_sink, install_format, AppLogFile, ERROR_SINK_TEST_DRAIN_LOCK, GATE_INNER_FILTER,
};
use super::HomePath;
use log::Log;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

fn shorten(folder: &str, text: &str) -> String {
    HomePath::new(folder).unwrap().shorten(text)
}

#[test]
fn a_path_under_the_folder_of_the_user_begins_with_a_tilde() {
    for (text, expected) in [
        ("cwd=/home/ana/work cli=codex", "cwd=~/work cli=codex"),
        (r#"["/home/ana/a", "/home/ana"]"#, r#"["~/a", "~"]"#),
        ("home is /home/ana.", "home is ~."),
        ("home is /home/ana", "home is ~"),
        ("PATH=/home/ana/bin:/home/ana/go", "PATH=~/bin:~/go"),
        ("file:///home/ana/a.txt", "file://~/a.txt"),
        ("no path — here", "no path — here"),
    ] {
        assert_eq!(shorten("/home/ana", text), expected);
        assert_eq!(shorten("/home/ana/", text), expected);
    }
}

#[test]
fn a_path_that_only_begins_with_the_same_letters_does_not_change() {
    for text in [
        "/home/anabel/work",
        "/home/ana2",
        "/home/ana-old/a",
        "/home/ana_old/a",
        "/home/ana.old/a",
        "/home/anañ/a",
        "/mnt/home/ana/a",
        "/home/Ana/a",
        "/home/an",
        "/home",
    ] {
        assert_eq!(shorten("/home/ana", text), text);
    }
    for text in [
        r"C:\Users\anabel\a",
        "C:/Users/ana-old/a",
        r"D:\Users\ana\a",
        r"C:\Users",
    ] {
        assert_eq!(shorten(r"C:\Users\ana", text), text);
    }
}

#[test]
fn a_windows_folder_is_found_with_each_separator_and_case() {
    for (text, expected) in [
        (r"cwd=C:\Users\ana\work cli", r"cwd=~\work cli"),
        ("cwd=C:/Users/ana/work cli", "cwd=~/work cli"),
        (r#"["C:\\Users\\ana\\a"]"#, r#"["~\\a"]"#),
        (r"\\?\c:\users\ANA\a", r"\\?\~\a"),
        (r"C:\Users\ana", "~"),
    ] {
        assert_eq!(shorten(r"C:\Users\ana", text), expected);
        assert_eq!(shorten(r"C:\Users\ana\", text), expected);
    }
    assert_eq!(
        shorten(r"\\server\people\ana", r"in \\server\people\ana\a"),
        r"in ~\a"
    );
}

#[test]
fn a_folder_with_letters_that_are_not_ascii_is_found() {
    assert_eq!(shorten("/home/josé", "ñ /home/josé/ñ"), "ñ ~/ñ");
    assert_eq!(shorten("/home/josé", "/home/jos"), "/home/jos");
    assert_eq!(shorten(r"C:\Users\José", r"C:\Users\José\ñ"), r"~\ñ");
}

#[test]
fn a_root_or_a_relative_folder_is_not_used() {
    for folder in ["", "/", "//", r"C:\", "C:", r"\\", "ana", "./ana"] {
        assert!(HomePath::new(folder).is_none(), "{folder}");
    }
}

#[test]
fn the_log_file_and_the_error_window_have_no_folder_of_the_user() {
    const TARGET: &str = "agentscommander_lib::tests::home_path";
    let home = dirs::home_dir().unwrap();
    let path = home.join("work").join("a.txt");
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("app.log");
    let _drain_guard = ERROR_SINK_TEST_DRAIN_LOCK.blocking_lock();
    {
        let mut builder = env_logger::Builder::new();
        builder.parse_filters(GATE_INNER_FILTER);
        let app_log = AppLogFile {
            file: Mutex::new(std::fs::File::create(&file).unwrap()),
            bytes: AtomicU64::new(0),
            path: file.clone(),
        };
        install_format(&mut builder, Arc::new(Some(Arc::new(app_log))), false);
        builder.build().log(
            &log::Record::builder()
                .level(log::Level::Error)
                .target(TARGET)
                .args(format_args!("cannot read {} or {path:?}", path.display()))
                .build(),
        );
    }
    let line = std::fs::read_to_string(&file).unwrap();
    let entry = error_sink()
        .drain()
        .into_iter()
        .find(|entry| entry.target == TARGET)
        .unwrap();
    for text in [&line, &entry.message] {
        assert!(!text.contains(&*home.to_string_lossy()), "{text}");
        assert_eq!(text.matches('~').count(), 2, "{text}");
    }
}
