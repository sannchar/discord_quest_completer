use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    let source = "../GameDatabase.cs";
    println!("cargo:rerun-if-changed={source}");
    let database = fs::read_to_string(source).expect("read bundled game database");
    let entries: Vec<_> = database
        .lines()
        .filter_map(|line| {
            let record = line.trim().strip_prefix("@\"")?.strip_suffix("\",")?;
            let (name, exe) = record.rsplit_once('|')?;
            let title = name.trim().replace("\"\"", "\"");
            let exe = exe.trim().replace("\"\"", "\"");
            if title.is_empty() || exe.is_empty() {
                return None;
            }
            Some(format!("{title}|{exe}"))
        })
        .collect();
    assert!(!entries.is_empty(), "bundled game database is empty");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(output.join("game-catalog.txt"), entries.join("\n"))
        .expect("write bundled game catalog");

    embed_windows_icon(&output);
}

fn embed_windows_icon(output: &PathBuf) {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico = PathBuf::from("assets/icon.ico")
        .canonicalize()
        .expect("locate assets/icon.ico");
    let ico_escaped = ico
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    let rc_path = output.join("icon.rc");
    let res_path = output.join("icon.res");
    let pp_path = output.join("rc_cat.cmd");
    fs::write(&rc_path, format!("1 ICON \"{ico_escaped}\"\n")).expect("write icon.rc");
    fs::write(
        &pp_path,
        "@echo off\r\nfor %%A in (%*) do if exist \"%%~A\" type \"%%~A\"\r\n",
    )
    .expect("write rc_cat.cmd");

    let status = Command::new("windres")
        .args([
            "--preprocessor",
            pp_path.to_str().expect("pp path"),
            "-i",
            rc_path.to_str().expect("rc path"),
            "-o",
            res_path.to_str().expect("res path"),
            "-O",
            "coff",
        ])
        .status()
        .expect("run windres for app icon");
    assert!(status.success(), "windres failed");
    println!(
        "cargo:rustc-link-arg-bin=discord-quest-runner={}",
        res_path.display()
    );
}
