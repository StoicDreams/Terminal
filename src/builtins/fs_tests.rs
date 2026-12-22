//! The tests of the fs commands.

use crate::builtins::testkit::{fails, ok, run_on};
use crate::system::played::Played;
use crate::testing::{run, temp_dir};

/// The separator of this computer's own paths, which real files' paths (the shell's folder, a file's) are written
/// with.
fn sep() -> char {
    std::path::MAIN_SEPARATOR
}

fn text(dir: &std::path::Path) -> String {
    crate::value::path_text(dir)
}

#[test]
fn cd_pwd_pushd_and_popd_move_the_shells_folder_only() {
    let dir = temp_dir("fs-cd");
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    let (out, _, code) = run(&dir, "cd a; pushd b; pwd; popd; pwd; cd -; basename (pwd); cd ..; cd missing");
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].ends_with("b") && lines[1].ends_with("a"), "{out}");
    assert_eq!(lines[2], "b");
    assert_eq!(code, 1);
}

#[test]
fn cd_goes_home_with_nothing_back_with_a_dash_and_to_a_file_values_folder() {
    let dir = temp_dir("fs-cd-home");
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    let (out, err, code) = run(&dir, "cd a/b; cd; pwd; cd (stat a); pwd; cd ~; pwd");
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(out, format!("{0}\n{0}{1}a\n{0}\n", text(&dir), sep()));
    assert!(fails("unset HOME; cd").contains("cd: no home folder is set"));
    assert!(fails("cd -").contains("cd: no folder before this one"));
    assert!(fails("pushd").contains("pushd: needs a folder"));
    assert!(fails("popd").contains("popd: no folder was kept by pushd"));
    // (A pushd to a folder that isn't there keeps nothing)
    assert!(fails("pushd missing; popd").contains("popd: no folder was kept by pushd"));
}

#[test]
fn ls_lists_as_file_values_with_its_flags() {
    let dir = temp_dir("fs-ls");
    std::fs::create_dir_all(dir.join("src/inner")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "12345").unwrap();
    std::fs::write(dir.join("src/inner/b.rs"), "").unwrap();
    std::fs::write(dir.join(".hidden"), "").unwrap();
    let (out, _, _) = run(&dir, "ls; ls -a | count; ls -R src --files; (ls src/a.rs).size; ls --dirs -R | each { $it.name }; ls --filter *.RS -R --name");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines, ["src", "2", "a.rs", "inner/b.rs", "5", "src", "src/inner", "src/a.rs", "src/inner/b.rs"]);
}

#[test]
fn ls_goes_as_deep_as_asked_shows_hidden_ones_alone_and_takes_several_paths() {
    let dir = temp_dir("fs-ls-depth");
    std::fs::create_dir_all(dir.join("a/b/c")).unwrap();
    std::fs::write(dir.join("a/b/c/deep.txt"), "").unwrap();
    std::fs::write(dir.join(".env"), "").unwrap();
    std::fs::write(dir.join("Z.txt"), "").unwrap();
    std::fs::write(dir.join("y.txt"), "").unwrap();
    let (out, err, _) = run(
        &dir,
        "ls --depth 1 --name | join ,; ls --depth 0 --name | join ,; ls --hidden --name; ls --force --name | join ,; ls --name y.txt a | join ,; ls --name ([\"y.txt\", \"Z.txt\"]) | join ,; ls --depth -1 --name | join ,",
    );
    assert_eq!(err, "");
    assert_eq!(out, "a,a/b,y.txt,Z.txt\na,y.txt,Z.txt\n.env\n.env,a,y.txt,Z.txt\ny.txt,b\ny.txt,Z.txt\na,y.txt,Z.txt\n");
}

/// A file named with a leading dot was hidden by the rules of the computer proxsh was built for: a played Linux on
/// Windows listed .env, and a played Windows on Linux hid it, where Windows hides only the files marked hidden.
#[test]
fn ls_hides_files_as_the_computer_it_plays_does() {
    let dir = temp_dir("fs-ls-played-hidden");
    std::fs::write(dir.join(".env"), "").unwrap();
    std::fs::write(dir.join("a.txt"), "").unwrap();
    let listed = |os: &'static str| run_on(&dir, Played { os, ..Played::default() }, "ls --name | join ,; ls --hidden --name | join ,").0;
    assert_eq!(listed("linux"), "a.txt\n.env\n");
    assert_eq!(listed("macos"), "a.txt\n.env\n");
    assert_eq!(listed("windows"), ".env,a.txt\n\n");
}

/// `ls -d` names folders themselves rather than what's in them, as Unix's ls -d does: `ls -d /tmp`, which pwsh runs
/// as the program on Linux, was refused as a flag ls didn't have.
#[test]
fn ls_d_lists_folders_themselves() {
    let dir = temp_dir("fs-ls-d");
    std::fs::create_dir(dir.join("d")).unwrap();
    std::fs::write(dir.join("d/inside.txt"), "x").unwrap();
    std::fs::write(dir.join("f.txt"), "abc").unwrap();
    let (out, err, code) = run(&dir, "ls -d d f.txt; ls -d");
    assert_eq!((out.as_str(), err.as_str(), code), ("d\nf.txt\n.\n", "", 0));
}

#[test]
fn ls_long_form_marks_folders_files_and_links() {
    let dir = temp_dir("fs-ls-long");
    std::fs::create_dir(dir.join("d")).unwrap();
    std::fs::write(dir.join("f.txt"), "abc").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("gone"), dir.join("dangling")).unwrap();
    let (out, err, _) = run(&dir, "ls -l");
    assert_eq!(err, "");
    let lines: Vec<&str> = out.lines().collect();
    let (folder, dangling, file) = if cfg!(unix) { (lines[0], Some(lines[1]), lines[2]) } else { (lines[0], None, lines[1]) };
    assert!(folder.starts_with("d            - ") && folder.ends_with("  d"), "{out}");
    assert!(file.starts_with("-            3 ") && file.ends_with("  f.txt"), "{out}");
    // (The time, to the minute: yyyy-MM-dd HH:mm)
    assert_eq!(file.len(), "-            3 2026-03-05 14:07  f.txt".len(), "{out}");
    if let Some(dangling) = dangling {
        assert!(dangling.starts_with("l ") && dangling.ends_with("  dangling"), "{out}");
    }
}

#[test]
fn ls_fails_for_a_path_not_there_and_a_flag_it_doesnt_know() {
    assert!(fails("ls missing").contains("ls: missing: no such file or folder"));
    assert!(fails("ls --depth x").contains("ls: --depth needs a number, not 'x'"));
    assert!(fails("ls -z").contains("ls: no flag -z (see ls --help)"));
    assert!(fails("ls --nothing").contains("ls: no flag --nothing (see ls --help)"));
}

#[test]
fn cat_and_save_read_and_write_text() {
    let dir = temp_dir("fs-cat");
    let (out, err, _) = run(
        &dir,
        "save notes.txt \"one\"; [\"two\", \"three\"] | save -a notes.txt; cat notes.txt; cat --lines notes.txt | count; cat --tail 1 notes.txt; cat --head 1 --lines notes.txt; cat none.txt",
    );
    assert_eq!(std::fs::read_to_string(dir.join("notes.txt")).unwrap(), "one\ntwo\nthree\n");
    assert_eq!(out, "one\ntwo\nthree\n3\nthree\none\n");
    assert!(err.contains("cat: none.txt: no such file"), "{err}");
}

#[test]
fn cat_reads_several_files_bytes_and_input_without_a_byte_order_mark() {
    let dir = temp_dir("fs-cat-more");
    std::fs::write(dir.join("a.txt"), "\u{feff}a1\na2\n").unwrap();
    std::fs::write(dir.join("b.txt"), "b1\n").unwrap();
    std::fs::write(dir.join("bin"), [0u8, 200, 65]).unwrap();
    let (out, err, _) = run(
        &dir,
        "cat a.txt b.txt; cat ([\"b.txt\"]); join , (cat --bytes bin); cat --raw b.txt; [\"x\", \"y\"] | cat; cat --head 2 --tail 1 a.txt b.txt; cat --totalcount 1 a.txt; cat --head -1 a.txt",
    );
    assert_eq!(err, "");
    assert_eq!(out, "a1\na2\nb1\nb1\n0,200,65\nb1\nx\ny\na2\na1\n\n");
    assert!(fails("cat").contains("cat: needs a file"));
    assert!(fails("cat --bytes missing").contains("cat: missing: "));
    assert!(fails("cat --head x missing.txt").contains("cat: missing.txt: no such file"));
    assert!(fails("touch f; cat --head x f").contains("cat: --head needs a number, not 'x'"));
    assert!(fails("touch f; cat --tail x f").contains("cat: --tail needs a number, not 'x'"));
    assert!(fails("cat --tail").contains("cat: --tail needs a value"));
    // (A folder can't be read as a file)
    assert!(fails("mkdir d; cat d").contains("cat: d: "));
}

#[test]
fn save_writes_values_input_or_bytes_and_makes_the_folders_above_with_p() {
    let dir = temp_dir("fs-save");
    let (out, err, _) = run(
        &dir,
        "save a.txt 1 2; [\"x\", \"y\"] | save b.txt; save -n c.txt word; save --bytes d.bin ([104, 105]); [104, 106] | save --bytes e.bin; save -p deep/er/f.txt there; save -f g.txt; save -a -n a.txt more",
    );
    assert_eq!((out.as_str(), err.as_str()), ("", ""));
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(read("a.txt"), "1\n2\nmore");
    assert_eq!(read("b.txt"), "x\ny\n");
    assert_eq!(read("c.txt"), "word");
    assert_eq!(read("d.bin"), "hi");
    assert_eq!(read("e.bin"), "hj");
    assert_eq!(read("deep/er/f.txt"), "there\n");
    assert_eq!(read("g.txt"), "");
    assert!(fails("save").contains("save: needs a file"));
    assert!(fails("save no/folder/x.txt hi").contains("save: no/folder/x.txt: "));
    assert!(fails("save --bytes no/folder/x.bin ([1])").contains("save: no/folder/x.bin: "));
    assert!(fails("save -a no/folder/x.txt hi").contains("save: no/folder/x.txt: "));
    assert!(fails("touch f; save -p f/x.txt hi").contains("save: "));
}

#[test]
fn cp_mv_rm_mkdir_and_touch_work_on_files_and_folders() {
    let dir = temp_dir("fs-files");
    let (_, err, _) = run(
        &dir,
        "mkdir a/b; touch a/b/f.txt; cp a c; cp -r a c; mv c/b/f.txt c/g.txt; rm a; rm -r a; rm missing; rm -f missing; mkdir c; mkdir -p c",
    );
    assert!(!dir.join("a").exists());
    assert!(dir.join("c/g.txt").is_file() && dir.join("c/b").is_dir());
    let errors: Vec<&str> = err.lines().collect();
    assert_eq!(errors.len(), 4, "{err}");
    assert!(errors[0].contains("cp: a is a folder: copy it with -r"));
    assert!(errors[1].contains("rm: a is a folder with files in it"));
    assert!(errors[2].contains("rm: missing: no such file or folder"));
    assert!(errors[3].contains("mkdir: c already exists"));
}

#[test]
fn cp_copies_files_into_folders_and_to_new_names_and_says_what_it_cant() {
    let dir = temp_dir("fs-cp");
    let (out, err, code) = run(
        &dir,
        "save a.txt A; save b.txt B; mkdir into; cp a.txt b.txt into; cp a.txt copy.txt; cp -f a.txt copy.txt; mkdir tree/sub -p; save tree/sub/t.txt T; cp -R tree into; cat into/a.txt into/b.txt copy.txt into/tree/sub/t.txt",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("A\nB\nA\nT\n", "", 0));
    assert!(fails("cp a.txt").contains("cp: needs what to copy and where to"));
    assert!(fails("touch a b; cp a b c").contains("c isn't a folder to copy several into"));
    assert!(fails("cp missing x").contains("cp: missing: no such file or folder"));
    assert!(fails("mkdir t; cp -r t t/inner").contains("cp: can't copy t into itself"));
    assert!(fails("touch a; cp a no/folder/a").contains("cp: a: "));
}

#[test]
fn mv_renames_moves_into_folders_and_merges_into_a_folder_already_there() {
    let dir = temp_dir("fs-mv");
    let (out, err, code) = run(
        &dir,
        "save a.txt A; save b.txt B; mkdir into; mv a.txt b.txt into; mv into/a.txt renamed.txt; mkdir -p src/same dest/same; save src/same/new.txt N; save dest/same/old.txt O; mv -f src/same dest; cat renamed.txt into/b.txt dest/same/new.txt dest/same/old.txt; exists src/same",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("A\nB\nN\nO\nfalse\n", "", 1));
    assert!(fails("mv a").contains("mv: needs what to copy and where to"));
    assert!(fails("touch a b; mv a b c").contains("c isn't a folder to move several into"));
    assert!(fails("mv missing x").contains("mv: missing: no such file or folder"));
    assert!(fails("touch a; mv a no/folder/a").contains("mv: a: "));
}

#[test]
fn rm_deletes_lists_piped_files_and_empty_folders() {
    let dir = temp_dir("fs-rm");
    let (out, err, code) = run(&dir, "touch a b c; mkdir empty; rm ([\"a\", \"b\"]); ls c | rm; rm empty; rm -f; ls --name | count");
    assert_eq!((out.as_str(), err.as_str(), code), ("0\n", "", 0));
    // (A file kept from deletion says why)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("fs-rm-locked");
        std::fs::create_dir(dir.join("locked")).unwrap();
        std::fs::write(dir.join("locked/f"), "").unwrap();
        std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o500)).unwrap();
        let (_, err, code) = run(&dir, "rm locked/f");
        std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o700)).unwrap();
        // (Root may delete it anyway)
        if dir.join("locked/f").exists() {
            assert!(err.contains("rm: locked/f: ") && code == 1, "{err}");
        }
    }
}

#[test]
fn mkdir_and_touch_make_what_they_name_and_give_it_with_passthru() {
    let dir = temp_dir("fs-mkdir");
    let (out, err, code) = run(
        &dir,
        "(mkdir --passthru x/y).name; (mkdir -p --passthru x/y).is_dir; mkdir ([\"l1\", \"l2\"]); (touch --passthru t.txt).size; touch -p deep/t.txt; save s.txt old; touch s.txt; cat s.txt; (touch --passthru ([\"u\", \"v\"])).count; exists l1 l2 deep/t.txt u v",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("x/y\ntrue\n0\nold\n2\ntrue\n", "", 0));
    assert!(fails("mkdir").contains("mkdir: needs a folder"));
    assert!(fails("touch").contains("touch: needs a file"));
    assert!(fails("touch f; mkdir f/sub").contains("mkdir: f/sub: "));
    assert!(fails("touch f; touch f/sub").contains("touch: f/sub: "));
    assert!(fails("touch f; touch -p f/sub/g").contains("touch: "));
}

#[test]
fn touch_marks_a_file_there_as_changed_now() {
    let dir = temp_dir("fs-touch");
    let file = dir.join("old.txt");
    std::fs::write(&file, "kept").unwrap();
    let long_ago = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(long_ago).unwrap();
    let (_, err, _) = run(&dir, "touch old.txt");
    assert_eq!(err, "");
    assert!(std::fs::metadata(&file).unwrap().modified().unwrap() > long_ago);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
}

#[test]
fn exists_succeeds_by_whether_paths_are_there_and_outputs_it() {
    let dir = temp_dir("fs-exists");
    std::fs::write(dir.join("f.txt"), "").unwrap();
    let (out, _, _) = run(
        &dir,
        "exists f.txt; if exists f.txt { echo yes }; if exists --dir f.txt { echo dir } else { echo not-dir }; exists f.txt none; test -f f.txt && echo file; test -d f.txt || echo not-a-folder",
    );
    assert_eq!(out, "true\nyes\nnot-dir\nfalse\nfile\nnot-a-folder\n");
}

#[test]
fn exists_and_test_take_every_form() {
    let dir = temp_dir("fs-exists-forms");
    std::fs::write(dir.join("f.txt"), "").unwrap();
    std::fs::create_dir(dir.join("d")).unwrap();
    let (out, _, _) = run(
        &dir,
        "exists --file f.txt; exists --file d; exists --dir d; exists --leaf f.txt; exists --container d; exists; exists ''; [\"f.txt\", \"d\"] | exists; test f.txt && echo e; test -e d && echo e2; test -e none || echo no; test -d d && echo d",
    );
    assert_eq!(out, "true\nfalse\ntrue\ntrue\ntrue\nfalse\nfalse\ntrue\ne\ne2\nno\nd\n");
    assert!(fails("test").contains("test: needs -e, -f or -d and a path"));
    assert!(fails("test -x f").contains("test: no test -x: -e, -f or -d"));
    assert!(fails("test a b c").contains("test: needs -e, -f or -d and a path"));
}

#[test]
fn stat_gives_file_values_and_fails_for_one_not_there() {
    let dir = temp_dir("fs-stat");
    std::fs::write(dir.join("f.txt"), "12").unwrap();
    let (out, err, _) = run(&dir, "let f = (stat f.txt); echo $f.name $f.size $f.ext $f.stem $f.kind $f.is_file; (stat .).is_dir; [\"f.txt\"] | stat | get name");
    assert_eq!(err, "");
    assert_eq!(out, "f.txt 2 .txt f file true\ntrue\nf.txt\n");
    assert!(fails("stat none").contains("stat: none: no such file or folder"));
    // (A path with no last part, as the root, is named as written)
    assert_eq!(ok("(stat /).name"), "/\n");
}

#[test]
fn paths_are_joined_and_split() {
    let dir = temp_dir("fs-paths");
    // (Joined and split as the played Linux writes paths, whichever computer runs the tests)
    let (out, _, _) = run(&dir, "join-path a b c.txt; basename a/b/c.txt; basename --stem a/c.tar.gz; basename --ext c.txt; dirname a/b/c.txt; dirname c.txt; tempdir");
    assert_eq!(out, "a/b/c.txt\nc.txt\nc.tar\n.txt\na/b\n\n/tmp-for-tests\n");
}

#[test]
fn paths_take_lists_input_and_odd_shapes() {
    assert_eq!(ok("join-path a /b \\\\c; join-path ([\"x\", \"y\"])"), "a/b/c\nx/y\n");
    assert_eq!(
        ok("basename a/b/; basename --ext noext; basename --leafbase x.y; basename --extension x.y; [\"p/q\", \"r\\\\s\"] | basename; basename \"\""),
        "b\n\nx\n.y\nq\ns\n\n"
    );
    assert_eq!(on("linux", "dirname /top; dirname a/b/; dirname 'a\\b\\c'; [\"x/y\"] | dirname"), "/\na\na\\b\nx\n");
    assert_eq!(on("windows", "dirname /top; dirname a/b/; dirname 'a\\b\\c'; [\"x/y\"] | dirname"), "\\\na\na\\b\nx\n");
    assert!(fails("join-path").contains("join-path: needs parts to join"));
}

#[test]
fn realpath_makes_whole_paths_and_fails_for_ones_not_there() {
    let dir = temp_dir("fs-realpath");
    std::fs::create_dir(dir.join("d")).unwrap();
    let (out, err, _) = run(&dir, "realpath d; [\"d\"] | realpath; realpath none");
    let whole = text(&dir.join("d"));
    assert_eq!(out, format!("{whole}\n{whole}\n"));
    assert!(err.contains("realpath: none: no such file or folder"), "{err}");
}

#[test]
fn tempdir_is_the_temporary_folder_or_a_new_one_of_its_own() {
    let dir = temp_dir("fs-tempdir");
    let (out, err, code) = run(
        &dir,
        &format!("export TMPDIR='{}'; let a = (tempdir --new); let b = (tempdir --new pre-); echo ($a != $b) (exists --dir $a $b) (basename $b | starts-with pre-) (dirname $a)", text(&dir)),
    );
    assert_eq!((out.as_str(), err.as_str(), code), (format!("true true true {}\n", text(&dir)).as_str(), "", 0));
    assert_eq!(ok("unset TMPDIR; export TEMP=/from-temp; tempdir; unset TEMP; export TMP=/from-tmp; tempdir"), "/from-temp\n/from-tmp\n");
    assert!(fails("export TMPDIR=/no/such/folder/here; tempdir --new").contains("tempdir: /no/such/folder/here: "));
    // (With none set, the computer's own)
    let none = |os: &'static str| {
        let played = Played { os, ..Played::default() };
        run_on(&temp_dir("fs-tempdir"), played, "unset TMPDIR; tempdir").0
    };
    assert_eq!(none("linux"), "/tmp\n");
    assert_eq!(none("windows"), "C:\\Windows\\Temp\n");
}

#[cfg(unix)]
#[test]
fn link_makes_symbolic_and_hard_links_and_replaces_one_with_f() {
    let dir = temp_dir("fs-link");
    std::fs::write(dir.join("target.txt"), "t").unwrap();
    std::fs::write(dir.join("other.txt"), "o").unwrap();
    let (out, err, code) = run(&dir, "(link target.txt soft.txt).name; link --hard target.txt hard.txt | ignore; link -f other.txt soft.txt | ignore; cat soft.txt hard.txt");
    assert_eq!((out.as_str(), err.as_str(), code), ("soft.txt\not\n", "", 0));
    assert!(std::fs::symlink_metadata(dir.join("soft.txt")).unwrap().file_type().is_symlink());
    assert!(fails("link a").contains("link: needs a target and where the link goes"));
    assert!(fails("touch a b; link a b").contains("link: b: "));
}

#[test]
fn full_path_tidies_a_path_whether_or_not_it_exists() {
    let dir = temp_dir("fs-full");
    let (out, err, _) = run(&dir, "full-path a/../b/./c.txt; full-path --is-rooted x; full-path --root x; [\"q\"] | full-path");
    assert_eq!(err, "");
    // (A relative path has no root, as [IO.Path]::GetPathRoot gives none; joined as the played Linux joins paths)
    assert_eq!(out, format!("{0}/b/c.txt\nfalse\n\n{0}/q\n", text(&dir)));
}

/// What a script prints on a played computer, wherever the tests run.
fn on(os: &'static str, script: &str) -> String {
    let (out, err, _, _) = run_on(&temp_dir("fs-played-paths"), Played { os, ..Played::default() }, script);
    assert_eq!(err, "", "{script}");
    out
}

#[test]
fn path_text_is_a_played_linux_computers_on_any_computer() {
    assert_eq!(on("linux", r"join-path a b c.txt; join-path 'a/' '/b'; join-path a 'C:\x'; dirname a/b/c.txt; dirname 'C:\a\b'; basename --stem 'x/y/z.tar.gz'"), "a/b/c.txt\na/b\na/C:\\x\na/b\nC:\\a\nz.tar\n");
    // (`C:` and `\` start no path on Linux, as .NET reads them there)
    assert_eq!(
        on("linux", r"full-path --is-rooted /x; full-path --is-rooted 'C:x'; full-path --is-rooted '\x'; full-path --is-qualified /x; full-path --is-qualified 'C:\x'; full-path --root /a/b; full-path --root 'C:\a'"),
        "true\nfalse\nfalse\ntrue\nfalse\n/\n\n"
    );
    assert_eq!(
        on("linux", "full-path /a/./b/../c; full-path --from /base x/../y; full-path --from /base /abs; relative-path /a/b /a/b/c/d; relative-path /a/B /a/b/c; relative-path /a /a"),
        "/a/c\n/base/y\n/abs\nc/d\n../b/c\n.\n"
    );
}

#[test]
fn path_text_is_a_played_windows_computers_on_any_computer() {
    assert_eq!(
        on("windows", r#"join-path a b c.txt; join-path 'C:\x' y; join-path 'a/' '/b'; join-path a 'C:\x'; join-path (["C:", "x"])"#),
        "a\\b\\c.txt\nC:\\x\\y\na/b\na\\C:\\x\nC:\\x\n"
    );
    assert_eq!(
        on("windows", r"dirname 'C:\a\b'; dirname 'C:\a'; dirname 'C:\'; dirname a/b/c.txt; basename 'C:\a\b.txt'; basename --stem 'C:\a\b.txt'; basename --ext 'C:\a\b.txt'"),
        "C:\\a\nC:\\\n\na\\b\nb.txt\nb\n.txt\n"
    );
    assert_eq!(
        on("windows", r"full-path --is-rooted 'C:\x'; full-path --is-rooted 'C:x'; full-path --is-rooted '\x'; full-path --is-rooted x; full-path --is-qualified 'C:\x'; full-path --is-qualified '\x'; full-path --is-qualified '\\srv\share'"),
        "true\ntrue\ntrue\nfalse\ntrue\nfalse\ntrue\n"
    );
    assert_eq!(on("windows", r"full-path --root 'C:\a\b'; full-path --root 'C:/a'; full-path --root '\a'; full-path --root a"), "C:\\\nC:\\\n\\\n\n");
    assert_eq!(
        on("windows", r"full-path 'C:\a\..\b'; full-path 'C:/a/./b'; full-path --from 'C:\base' 'x\..\y'; full-path --from 'C:\base' '\top'; full-path --from 'C:\base' 'D:\other'"),
        "C:\\b\nC:\\a\\b\nC:\\base\\y\nC:\\top\nD:\\other\n"
    );
    // (Names differ by case only on Linux; other drives have no way between them)
    assert_eq!(
        on("windows", r"relative-path 'C:\a\B' 'c:\a\b\c\d'; relative-path 'C:\a\b' 'C:\a\x'; relative-path 'C:\a' 'D:\b'; relative-path 'C:\a' 'C:\A'"),
        "c\\d\n..\\x\nD:\\b\n.\n"
    );
}

#[test]
fn relative_path_goes_up_and_down_between_folders() {
    let dir = temp_dir("fs-relative");
    let (out, err, _) = run(&dir, &format!("relative-path a/b a/c/d.txt; relative-path a a; relative-path a a/b; relative-path {0}/x {0}/x/y", text(&dir)));
    assert_eq!(err, "");
    assert_eq!(out, "../c/d.txt\n.\nb\ny\n");
    assert!(fails("relative-path a").contains("relative-path: needs a folder and a path"));
}

#[test]
fn special_folders_are_named_as_dotnet_names_them_on_each_computer() {
    let folders = "special-folder UserProfile; special-folder Desktop; special-folder desktopdirectory; special-folder MyDocuments; special-folder personal; special-folder MyMusic; special-folder MyPictures; special-folder MyVideos; special-folder ApplicationData; special-folder LocalApplicationData; special-folder CommonApplicationData; special-folder Fonts; special-folder ProgramFiles";
    let on = |os: &'static str, env: &str| {
        let played = Played { os, ..Played::default() };
        let (out, err, _, _) = run_on(&temp_dir("fs-special"), played, &format!("export HOME=/home/me; {env}{folders}"));
        assert_eq!(err, "");
        out
    };
    // (Joined with the played computer's separator, whichever computer runs the tests)
    let j = |parts: &[&str]| parts.join("/");
    let w = |parts: &[&str]| parts.join("\\");
    let linux = on("linux", "");
    let expected_linux = [
        "/home/me".to_string(),
        j(&["/home/me", "Desktop"]),
        j(&["/home/me", "Desktop"]),
        j(&["/home/me", "Documents"]),
        j(&["/home/me", "Documents"]),
        j(&["/home/me", "Music"]),
        j(&["/home/me", "Pictures"]),
        j(&["/home/me", "Videos"]),
        j(&["/home/me", ".config"]),
        j(&["/home/me", ".local/share"]),
        "/usr/share".into(),
        j(&["/home/me", ".fonts"]),
        String::new(),
    ];
    assert_eq!(linux, expected_linux.join("\n") + "\n");
    let xdg = on("linux", "export XDG_CONFIG_HOME=/cfg; export XDG_DATA_HOME=/data; ");
    assert!(xdg.contains("\n/cfg\n/data\n"), "{xdg}");
    let mac = on("macos", "");
    let lines: Vec<&str> = mac.lines().collect();
    assert_eq!(lines[7], j(&["/home/me", "Movies"]));
    assert_eq!(lines[8], j(&["/home/me", "Library/Application Support"]));
    assert_eq!(lines[9], j(&["/home/me", "Library/Application Support"]));
    assert_eq!(lines[11], j(&["/home/me", "Library/Fonts"]));
    let windows = on(
        "windows",
        "export APPDATA=/r; export LOCALAPPDATA=/l; export ProgramData=/pd; export ProgramFiles=/pf; export SystemRoot=/w; ",
    );
    let lines: Vec<&str> = windows.lines().collect();
    assert_eq!(lines[8..], ["/r", "/l", "/pd", &w(&["/w", "Fonts"]), "/pf"]);
    let (more, _, _, _) = run_on(
        &temp_dir("fs-special"),
        Played { os: "windows", ..Played::default() },
        "export APPDATA=/r; export LOCALAPPDATA=/l; export SystemRoot=/w; special-folder System; special-folder Windows; special-folder Startup; special-folder Programs; special-folder Recent; special-folder nothing; special-folder ProgramFilesX86",
    );
    let lines: Vec<&str> = more.lines().collect();
    assert_eq!(
        lines,
        [
            w(&["/w", "System32"]),
            "/w".into(),
            w(&["/r", "Microsoft\\Windows\\Start Menu\\Programs\\Startup"]),
            w(&["/r", "Microsoft\\Windows\\Start Menu\\Programs"]),
            w(&["/l", "Microsoft\\Windows"]),
            String::new(),
            String::new(),
        ]
    );
    assert!(fails("special-folder").contains("special-folder: needs a folder's name"));
}

#[test]
fn nothing_piped_to_rm_deletes_nothing() {
    let dir = temp_dir("rm-empty");
    std::fs::create_dir_all(dir.join("logs")).unwrap();
    let (out, err, code) = run(&dir, "set stop-on-error\nls -a logs | rm -r\necho done\nrm");
    assert_eq!(out, "done\n");
    assert!(err.contains("rm: needs what to delete"), "{err}");
    assert_eq!(code, 1);
}

#[test]
fn text_in_utf16_with_its_mark_is_read_as_get_content_reads_it() {
    let dir = temp_dir("utf16");
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend("one\ntwo".encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(dir.join("u.txt"), bytes).unwrap();
    std::fs::write(dir.join("b.txt"), [0xef, 0xbb, 0xbf, b'h', b'i']).unwrap();
    let (out, err, _) = crate::testing::run(&dir, "cat --lines u.txt | join ,; cat b.txt");
    assert_eq!((out.as_str(), err.as_str()), ("one,two\nhi\n", ""));
}

/// A file's permissions set from .NET's UnixFileMode names or their number, as SetUnixFileMode sets them
/// (2026-12-10: the scripts' tests make their stand-in programs runnable so, which wasn't translated).
#[cfg(unix)]
#[test]
fn file_mode_sets_permissions_from_unix_file_mode_names() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("fs-mode");
    std::fs::write(dir.join("tool"), "x").unwrap();
    let mode = || std::fs::metadata(dir.join("tool")).unwrap().permissions().mode() & 0o7777;
    assert_eq!(ok_in(&dir, "file-mode tool \"UserRead, UserWrite, UserExecute\""), "");
    assert_eq!(mode(), 0o700);
    // (chmod's number, whose digits are octal: 2026-12-15, 755 was read as a decimal number, setting 1363)
    for (number, bits) in [("755", 0o755), ("0644", 0o644), ("\"600\"", 0o600), ("0o4711", 0o4711)] {
        assert_eq!(ok_in(&dir, &format!("file-mode tool {number}")), "");
        assert_eq!(mode(), bits, "{number}");
    }
    for wrong in ["789", "77777"] {
        let (_, err, _) = run(&dir, &format!("file-mode tool {wrong}"));
        assert!(err.contains(&format!("'{wrong}' isn't a file mode")), "{err}");
        assert_eq!(mode(), 0o4711, "{wrong}");
    }
    let (_, err, _) = run(&dir, "file-mode tool \"UserRead, Everyone\"");
    assert!(err.contains("'UserRead, Everyone' isn't a file mode"), "{err}");
    std::fs::write(dir.join("t.ps1"), "[System.IO.File]::SetUnixFileMode((Join-Path $PSScriptRoot 'tool'), [System.IO.UnixFileMode]'UserRead, UserExecute')\n").unwrap();
    assert_eq!(ok_in(&dir, "./t.ps1"), "");
    assert_eq!(mode(), 0o500);
    // (A PowerShell script's number is the number itself, as .NET takes it: 493 is 0755)
    std::fs::write(dir.join("n.ps1"), "[System.IO.File]::SetUnixFileMode((Join-Path $PSScriptRoot 'tool'), 493)\n").unwrap();
    assert_eq!(ok_in(&dir, "./n.ps1"), "");
    assert_eq!(mode(), 0o755);
}

/// (Only the Linux and macOS file-mode test uses it)
#[cfg(unix)]
fn ok_in(dir: &std::path::Path, script: &str) -> String {
    let (out, err, code) = run(dir, script);
    assert_eq!((err.as_str(), code), ("", 0), "{script}");
    out
}

/// An empty path names nothing: read as a path it was this folder, so `rm -r ''` (or a variable left empty) deleted
/// the folder the script ran in, and cp and mv took it as what to copy or move.
#[test]
fn an_empty_path_deletes_copies_and_moves_nothing() {
    let dir = temp_dir("fs-empty-path");
    std::fs::write(dir.join("kept.txt"), "k").unwrap();
    let (_, err, code) = run(&dir, "let gone = ''\nrm -r -f $gone");
    assert!(err.contains("rm: an empty path names nothing to delete") && code == 1, "{err}");
    assert!(dir.join("kept.txt").is_file());
    for script in ["cp -r '' copy", "mv '' moved"] {
        let (_, err, code) = run(&dir, script);
        assert!(err.contains("an empty path names nothing") && code == 1, "{script}: {err}");
    }
    assert!(dir.join("kept.txt").is_file() && !dir.join("copy").exists() && !dir.join("moved").exists());
}

/// A file copied onto itself (by its name, into its own folder, or through a link) was emptied before it was read.
#[test]
fn a_file_copied_onto_itself_is_kept() {
    let dir = temp_dir("fs-cp-self");
    std::fs::write(dir.join("f.txt"), "content").unwrap();
    for script in ["cp f.txt f.txt", "cp f.txt ."] {
        let (_, err, code) = run(&dir, script);
        assert!(err.contains("cp: can't copy f.txt onto itself") && code == 1, "{script}: {err}");
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "content", "{script}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.join("f.txt"), dir.join("link.txt")).unwrap();
        let (_, err, code) = run(&dir, "cp f.txt link.txt");
        assert!(err.contains("onto itself") && code == 1, "{err}");
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "content");
    }
}

/// A link inside a folder copied with -r that leads back to the folder copied forever, until the paths were too
/// long or the stack ran out; and a folder copied into itself through a link did the same.
#[cfg(unix)]
#[test]
fn a_folder_copy_stops_at_a_link_leading_back_into_it() {
    let dir = temp_dir("fs-cp-loop");
    std::fs::create_dir_all(dir.join("tree/sub")).unwrap();
    std::fs::write(dir.join("tree/sub/f.txt"), "f").unwrap();
    std::os::unix::fs::symlink(dir.join("tree"), dir.join("tree/sub/back")).unwrap();
    let (_, err, code) = run(&dir, "cp -r tree copy");
    assert!(err.contains("leads back to a folder being copied") && code == 1, "{err}");
    std::fs::remove_file(dir.join("tree/sub/back")).unwrap();
    std::os::unix::fs::symlink(dir.join("tree"), dir.join("alias")).unwrap();
    let (_, err, code) = run(&dir, "cp -r tree alias/inner");
    assert!(err.contains("cp: can't copy tree into itself") && code == 1, "{err}");
    assert!(!dir.join("tree/inner").exists());
    // (A link to a folder elsewhere is copied as what it holds)
    std::fs::create_dir(dir.join("other")).unwrap();
    std::fs::write(dir.join("other/o.txt"), "o").unwrap();
    std::os::unix::fs::symlink(dir.join("other"), dir.join("tree/sub/out")).unwrap();
    assert_eq!(run(&dir, "cp -r tree copied; cat copied/sub/out/o.txt").0, "o\n");
}

/// save wrote a file in place, so a failure part way left it cut short; now it's written beside it and put in its
/// place, through a link to the file the link names, with the file's permissions kept.
#[test]
fn save_replaces_a_file_whole_keeping_its_permissions_and_links() {
    let dir = temp_dir("fs-save-whole");
    std::fs::write(dir.join("f.txt"), "old").unwrap();
    // (The file as it was stays whole until the new one takes its place: one open still reads the old text)
    let mut before = std::fs::File::open(dir.join("f.txt")).unwrap();
    let (_, err, code) = run(&dir, "save f.txt new; save /dev/null gone");
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "new\n");
    let mut kept = String::new();
    std::io::Read::read_to_string(&mut before, &mut kept).unwrap();
    drop(before);
    if cfg!(unix) {
        assert_eq!(kept, "old");
    }
    let names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["f.txt"], "no file is left beside it");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("f.txt"), std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(dir.join("f.txt"), dir.join("link.txt")).unwrap();
        assert_eq!(run(&dir, "save link.txt through").1, "");
        assert!(std::fs::symlink_metadata(dir.join("link.txt")).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "through\n");
        assert_eq!(std::fs::metadata(dir.join("f.txt")).unwrap().permissions().mode() & 0o777, 0o640);
        // (A file this user may not write stays as it is)
        std::fs::set_permissions(dir.join("f.txt"), std::fs::Permissions::from_mode(0o440)).unwrap();
        let (_, err, code) = run(&dir, "save f.txt replaced");
        std::fs::set_permissions(dir.join("f.txt"), std::fs::Permissions::from_mode(0o640)).unwrap();
        if std::fs::read_to_string(dir.join("f.txt")).unwrap() != "replaced\n" {
            assert!(err.contains("save: f.txt: ") && code == 1, "{err}");
        }
    }
    assert!(fails("mkdir d; save d x").contains("save: d: "));
}

/// save --bytes cut a number over 255 to its low byte and left out values that weren't numbers, writing a file
/// other than the one asked for; and it didn't add to the file with -a or make its folders with -p.
#[test]
fn save_bytes_takes_bytes_alone_and_adds_or_makes_folders() {
    let dir = temp_dir("fs-save-bytes");
    let (_, err, code) = run(&dir, "save --bytes a.bin ([256])");
    assert!(err.contains("save: '256' isn't a byte (0 to 255)") && code == 1, "{err}");
    let (_, err, code) = run(&dir, "save --bytes a.bin ([65, 'x'])");
    assert!(err.contains("save: 'x' isn't a byte (0 to 255)") && code == 1, "{err}");
    assert!(!dir.join("a.bin").exists());
    let (_, err, code) = run(&dir, "save --bytes -p deep/b.bin ([104]); save --bytes -a deep/b.bin ([105])");
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(std::fs::read_to_string(dir.join("deep/b.bin")).unwrap(), "hi");
}

/// The lines of several files: a file without a line end at its end ran into the next file's first line.
#[test]
fn cat_keeps_each_files_lines_apart() {
    let dir = temp_dir("fs-cat-apart");
    std::fs::write(dir.join("a.txt"), "a1\na2").unwrap();
    std::fs::write(dir.join("b.txt"), "b1\n").unwrap();
    assert_eq!(run(&dir, "cat --lines a.txt b.txt | join ,; cat --tail 2 a.txt b.txt").0, "a1,a2,b1\na2\nb1\n");
    // (Read whole, the files are as they are, one after the other)
    assert_eq!(run(&dir, "cat a.txt b.txt").0, "a1\na2b1\n");
}

/// A new temporary folder is this user's alone, as .NET's CreateTempSubdirectory makes it.
#[cfg(unix)]
#[test]
fn a_new_temporary_folder_is_this_users_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("fs-tempdir-mode");
    let (out, err, _) = run(&dir, &format!("export TMPDIR='{}'; tempdir --new", text(&dir)));
    assert_eq!(err, "");
    assert_eq!(std::fs::metadata(out.trim()).unwrap().permissions().mode() & 0o777, 0o700);
}

/// cp and mv always replaced a file already at the target, with no way to keep it as Move-Item without -Force and
/// File.Move/File.Copy without overwrite do; -n keeps it, failing.
#[test]
fn cp_and_mv_keep_a_file_already_there_with_n() {
    let dir = temp_dir("fs-no-clobber");
    std::fs::write(dir.join("a.txt"), "new").unwrap();
    std::fs::write(dir.join("b.txt"), "kept").unwrap();
    std::fs::create_dir(dir.join("into")).unwrap();
    std::fs::write(dir.join("into/a.txt"), "kept too").unwrap();
    for script in ["cp -n a.txt b.txt", "mv -n a.txt b.txt", "mv --no-clobber a.txt into", "cp -n a.txt into"] {
        let (_, err, code) = run(&dir, script);
        assert!(err.contains("already exists") && code == 1, "{script}: {err}");
    }
    assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "kept");
    assert_eq!(std::fs::read_to_string(dir.join("into/a.txt")).unwrap(), "kept too");
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "new");
    assert_eq!(run(&dir, "mv -n a.txt c.txt; cp -n c.txt d.txt; cat --lines c.txt d.txt | join ,").0, "new,new\n");
}

/// What Remove-Item leaves without -Force is found in a folder's folders too: a read-only file, and on Unix one whose
/// name starts with a dot.
#[test]
fn read_only_and_hidden_files_are_guarded() {
    let dir = temp_dir("guarded");
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    std::fs::write(dir.join("a/b/plain.txt"), "p").unwrap();
    assert_eq!(crate::builtins::fs::guarded(&dir.join("a")), None);
    let kept = dir.join("a/b/kept.txt");
    std::fs::write(&kept, "k").unwrap();
    let was = std::fs::metadata(&kept).unwrap().permissions();
    let mut read_only = was.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&kept, read_only).unwrap();
    assert_eq!(crate::builtins::fs::guarded(&dir.join("a")), Some(kept.clone()));
    std::fs::set_permissions(&kept, was).unwrap();
    assert_eq!(crate::builtins::fs::guarded(&dir.join("a")), None);
    #[cfg(unix)]
    {
        std::fs::write(dir.join("a/b/.hidden"), "h").unwrap();
        assert_eq!(crate::builtins::fs::guarded(&dir.join("a")), Some(dir.join("a/b/.hidden")));
    }
}

/// A file replaced keeps its permissions, and is never open to others while it's written.
#[cfg(unix)]
#[test]
fn a_private_file_is_private_while_its_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let path = temp_dir("private").join("key.txt");
    std::fs::write(&path, "old").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    let mut seen = 0;
    crate::builtins::fs::write_whole_with(&path, &mut |file| {
        seen = file.metadata()?.permissions().mode() & 0o777;
        std::io::Write::write_all(file, b"new")
    })
    .unwrap();
    assert_eq!(seen, 0o600);
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);
}
