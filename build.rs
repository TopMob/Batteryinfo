use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/Volt.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let res = out.join("volt.res");
    let rc = env::var_os("RC")
        .map(PathBuf::from)
        .or_else(|| {
            let kits =
                PathBuf::from(env::var_os("ProgramFiles(x86)")?).join(r"Windows Kits\10\bin");
            fs::read_dir(kits)
                .ok()?
                .flatten()
                .map(|e| e.path().join(r"x64\rc.exe"))
                .filter(|p| p.exists())
                .max()
        })
        .unwrap_or_else(|| "rc.exe".into());
    let src = out.join("volt.rc");
    fs::write(
        &src,
        "1 ICON \"assets/Volt.ico\"\n1 24 \"assets/app.manifest\"\n",
    )
    .unwrap();
    let status = Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg(src)
        .status()
        .expect("Install Windows SDK or set RC");
    assert!(status.success());
    println!("cargo:rustc-link-arg-bin=Volt={}", res.display());
}
