use super::HomePath;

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
