//! Build helper that works the same from Linux, Windows and Termux:
//!
//!     cargo xtask build <linux|linux-arm64|windows|android|android-arm|android-x86_64|TRIPLE> [--debug]
//!
//! - Target equals the host: plain cargo.
//! - Android from another host: cargo with the NDK's clang as compiler and
//!   linker, then the .so is packaged into a signed APK.
//! - Anything else (Linux/Windows from a foreign host): `cargo zigbuild`.

use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

type Res<T> = Result<T, String>;

const PACKAGE: &str = "freeclip";
const API_LEVEL: u32 = 23;
/// Oldest glibc the Linux binaries need when cross-built with Zig.
const GLIBC: &str = "2.28";
const USAGE: &str = "usage: cargo xtask build \
    <linux|linux-arm64|windows|android|android-arm|android-x86_64|TRIPLE> [--debug]";

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        exit(1);
    }
}

fn run() -> Res<()> {
    let mut args = env::args().skip(1);
    if args.next().as_deref() != Some("build") {
        return Err(USAGE.into());
    }
    let (mut name, mut debug) = (None, false);
    for arg in args {
        match arg.as_str() {
            "--debug" => debug = true,
            _ if name.is_none() => name = Some(arg),
            _ => return Err(USAGE.into()),
        }
    }
    let name = name.ok_or_else(|| USAGE.to_string())?;

    // Paths below are relative to the repository root.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("cannot find the repository root")?;
    env::set_current_dir(root).map_err(|e| e.to_string())?;

    let host = host_triple()?;
    let target = resolve(&name, &host);
    let native = target == host;
    let android = target.contains("android");
    let profile = if debug { "debug" } else { "release" };

    let mut cmd = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    let mut hint = String::new();
    if android {
        // The cdylib is requested here instead of in Cargo.toml, so desktop
        // builds do not also produce a useless shared library.
        cmd.args(["rustc", "-p", PACKAGE, "--lib", "--crate-type", "cdylib"]);
        if !native {
            cmd.args(["--target", &target]);
            ndk_env(&mut cmd, &target, &host)?;
        }
    } else if native {
        cmd.args(["build", "-p", PACKAGE]);
    } else {
        let zig_target = if target.ends_with("linux-gnu") {
            format!("{target}.{GLIBC}")
        } else {
            target.clone()
        };
        cmd.args(["zigbuild", "-p", PACKAGE, "--target", &zig_target]);
        hint = "\nCross builds need Zig on PATH and `cargo install cargo-zigbuild`, \
                plus `rustup target add <triple>`."
            .into();
    }
    if !debug {
        cmd.arg("--release");
    }
    if host.contains("windows") && !native {
        // CMake would otherwise pick a Visual Studio generator for libopus.
        cmd.env("CMAKE_GENERATOR", env::var("CMAKE_GENERATOR").unwrap_or("Ninja".into()));
    }
    run_cmd(&mut cmd).map_err(|e| format!("{e}{hint}"))?;

    let mut out = PathBuf::from("target");
    if !native {
        out.push(&target);
    }
    out.push(profile);

    if android {
        let apk = package_apk(&target, &out)?;
        println!("\nBuilt {}", apk.display());
    } else {
        let exe = if target.contains("windows") {
            format!("{PACKAGE}.exe")
        } else {
            PACKAGE.to_string()
        };
        println!("\nBuilt {}", out.join(exe).display());
    }
    Ok(())
}

fn host_triple() -> Res<String> {
    let out = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|e| format!("could not run rustc: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(str::to_string)
        .ok_or_else(|| "rustc -vV did not report a host".to_string())
}

fn resolve(name: &str, host: &str) -> String {
    match name {
        "linux" => "x86_64-unknown-linux-gnu",
        "linux-arm64" => "aarch64-unknown-linux-gnu",
        "windows" if host.ends_with("windows-msvc") => "x86_64-pc-windows-msvc",
        "windows" => "x86_64-pc-windows-gnu",
        "android" => "aarch64-linux-android",
        "android-arm" => "armv7-linux-androideabi",
        "android-x86_64" => "x86_64-linux-android",
        other => other,
    }
    .to_string()
}

fn run_cmd(cmd: &mut Command) -> Res<()> {
    let program = cmd.get_program().to_owned();
    let status = cmd
        .status()
        .map_err(|e| format!("could not run {program:?}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program:?} failed ({status})"))
    }
}

// ---------------------------------------------------------------- Android NDK

fn sdk_dir() -> Option<PathBuf> {
    ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .find_map(env::var_os)
        .map(PathBuf::from)
}

/// "27.0.12077973" and "34.0.0" sort numerically, so 9 < 10.
fn version_key(p: &Path) -> Vec<u32> {
    p.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|s| s.parse().ok())
        .collect()
}

fn newest_subdir(dir: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort_by_key(|p| version_key(p));
    dirs.pop()
}

fn find_ndk() -> Res<PathBuf> {
    for var in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "NDK_HOME"] {
        if let Some(v) = env::var_os(var) {
            return Ok(v.into());
        }
    }
    sdk_dir()
        .and_then(|sdk| newest_subdir(&sdk.join("ndk")))
        .ok_or_else(|| {
            "Android NDK not found. Set ANDROID_NDK_HOME, or ANDROID_HOME with an NDK installed."
                .to_string()
        })
}

/// Point cargo, the cc crate and the cmake crate (libopus, Oboe) at the NDK.
fn ndk_env(cmd: &mut Command, target: &str, host: &str) -> Res<()> {
    let ndk = find_ndk()?;
    let tag = if host.contains("windows") {
        "windows-x86_64"
    } else if host.contains("apple") {
        "darwin-x86_64"
    } else {
        "linux-x86_64"
    };
    let bin = ndk.join("toolchains/llvm/prebuilt").join(tag).join("bin");
    let clang_target = if target == "armv7-linux-androideabi" {
        "armv7a-linux-androideabi"
    } else {
        target
    };
    let script = if host.contains("windows") { ".cmd" } else { "" };
    let cc = bin.join(format!("{clang_target}{API_LEVEL}-clang{script}"));
    let cxx = bin.join(format!("{clang_target}{API_LEVEL}-clang++{script}"));
    let ar = bin.join(if host.contains("windows") {
        "llvm-ar.exe"
    } else {
        "llvm-ar"
    });
    if !cc.exists() {
        return Err(format!(
            "{} not found. Is ANDROID_NDK_HOME a complete NDK?",
            cc.display()
        ));
    }
    let t = target.replace('-', "_");
    cmd.env(format!("CC_{t}"), &cc)
        .env(format!("CXX_{t}"), &cxx)
        .env(format!("AR_{t}"), &ar)
        .env(format!("CARGO_TARGET_{}_LINKER", t.to_uppercase()), &cc)
        .env("ANDROID_NDK_HOME", &ndk)
        .env("ANDROID_NDK_ROOT", &ndk)
        .env("ANDROID_NDK", &ndk)
        .env("ANDROID_PLATFORM", format!("android-{API_LEVEL}"));
    Ok(())
}

// ------------------------------------------------------------------ APK steps

/// An SDK build-tools program, or the bare name to be found on PATH (Termux).
fn tool(name: &str) -> PathBuf {
    if let Some(dir) = sdk_dir().and_then(|sdk| newest_subdir(&sdk.join("build-tools"))) {
        for ext in ["", ".exe", ".bat"] {
            let p = dir.join(format!("{name}{ext}"));
            if p.is_file() {
                return p;
            }
        }
    }
    PathBuf::from(name)
}

fn android_jar() -> Res<PathBuf> {
    if let Some(p) = env::var_os("ANDROID_JAR") {
        return Ok(p.into());
    }
    if let Some(dir) = sdk_dir().and_then(|sdk| newest_subdir(&sdk.join("platforms"))) {
        let jar = dir.join("android.jar");
        if jar.is_file() {
            return Ok(jar);
        }
    }
    // Termux's `aapt` package ships one.
    if let Some(prefix) = env::var_os("PREFIX") {
        let jar = Path::new(&prefix).join("share/aapt/android.jar");
        if jar.is_file() {
            return Ok(jar);
        }
    }
    Err("android.jar not found. Install an SDK platform (ANDROID_HOME) or set ANDROID_JAR.".into())
}

/// Copy every entry of `src` untouched, then add the library (uncompressed)
/// and `extras` (name inside the APK, file on disk).
fn add_lib(
    src: &Path,
    dst: &Path,
    lib: &Path,
    abi: &str,
    extras: &[(String, PathBuf)],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut input = zip::ZipArchive::new(File::open(src)?)?;
    let mut out = zip::ZipWriter::new(File::create(dst)?);
    for i in 0..input.len() {
        out.raw_copy_file(input.by_index_raw(i)?)?;
    }
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    out.start_file(format!("lib/{abi}/lib{PACKAGE}.so"), options.clone())?;
    std::io::copy(&mut File::open(lib)?, &mut out)?;
    for (name, path) in extras {
        out.start_file(name.as_str(), options.clone())?;
        std::io::copy(&mut File::open(path)?, &mut out)?;
    }
    out.finish()?;
    Ok(())
}

fn files_with_ext(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                files_with_ext(&path, ext, out);
            } else if path.extension().is_some_and(|e| e == ext) {
                out.push(path);
            }
        }
    }
}

/// Compile android/java with javac and convert it to classes.dex with d8.
/// d8 is found in the SDK build-tools; set D8 to a program to use another
/// (build_termux.sh does this on Termux).
fn build_dex(work: &Path) -> Res<PathBuf> {
    let jar = android_jar()?;
    let mut sources = Vec::new();
    files_with_ext(Path::new("android/java"), "java", &mut sources);
    if sources.is_empty() {
        return Err("no Java sources found in android/java".into());
    }
    let (classes, dex) = (work.join("classes"), work.join("dex"));
    for dir in [&classes, &dex] {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    run_cmd(
        Command::new("javac")
            .args(["-source", "8", "-target", "8", "-Xlint:-options", "-bootclasspath"])
            .arg(&jar)
            .arg("-d")
            .arg(&classes)
            .args(&sources),
    )
    .map_err(|e| format!("{e} (javac comes with a JDK)"))?;
    let mut class_files = Vec::new();
    files_with_ext(&classes, "class", &mut class_files);
    let d8 = env::var_os("D8").map(PathBuf::from).unwrap_or_else(|| tool("d8"));
    run_cmd(
        Command::new(d8)
            .args(["--min-api", "23", "--lib"])
            .arg(&jar)
            .arg("--output")
            .arg(&dex)
            .args(&class_files),
    )
    .map_err(|e| format!("{e} (d8 is in the SDK build-tools; or set D8)"))?;
    Ok(dex.join("classes.dex"))
}

/// Debug keystore, created on first use. Set ANDROID_KEYSTORE (and
/// ANDROID_KEYSTORE_PASS) to sign with your own key instead.
fn keystore(work: &Path) -> Res<(PathBuf, String)> {
    if let Some(ks) = env::var_os("ANDROID_KEYSTORE") {
        let pass = env::var("ANDROID_KEYSTORE_PASS").unwrap_or_else(|_| "android".into());
        return Ok((ks.into(), pass));
    }
    let ks = work.join("debug.keystore");
    if !ks.exists() {
        run_cmd(
            Command::new("keytool")
                .args(["-genkeypair", "-keystore"])
                .arg(&ks)
                .args([
                    "-storepass", "android", "-keypass", "android",
                    "-alias", "androiddebugkey",
                    "-dname", "CN=Android Debug,O=Android,C=US",
                    "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000",
                ]),
        )
        .map_err(|e| format!("{e} (keytool comes with a JDK)"))?;
    }
    Ok((ks, "android".into()))
}

fn package_apk(target: &str, out: &Path) -> Res<PathBuf> {
    let abi = match target {
        "aarch64-linux-android" => "arm64-v8a",
        "armv7-linux-androideabi" => "armeabi-v7a",
        "x86_64-linux-android" => "x86_64",
        "i686-linux-android" => "x86",
        other => return Err(format!("no Android ABI known for {other}")),
    };
    let lib = out.join(format!("lib{PACKAGE}.so"));
    if !lib.is_file() {
        return Err(format!("{} was not produced", lib.display()));
    }
    let work = PathBuf::from("target/apk");
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let (base, unaligned, aligned) = (
        work.join("base.apk"),
        work.join("unaligned.apk"),
        work.join("aligned.apk"),
    );
    let apk = work.join(format!("{PACKAGE}-{abi}.apk"));

    // 1. Compile the manifest into an APK that has no code yet.
    run_cmd(
        Command::new(tool("aapt2"))
            .args(["link", "-0", "arsc", "-o"])
            .arg(&base)
            .arg("-I")
            .arg(android_jar()?)
            .arg("--manifest")
            .arg("android/AndroidManifest.xml"),
    )?;
    // 2. Add classes.dex and lib/<abi>/libfreeclip.so.
    let mut extras = vec![("classes.dex".to_string(), build_dex(&work)?)];
    if let Some(libcxx) = env::var_os("ANDROID_LIBCXX_SHARED") {
        extras.push((format!("lib/{abi}/libc++_shared.so"), libcxx.into()));
    }
    add_lib(&base, &unaligned, &lib, abi, &extras)
        .map_err(|e| format!("building the APK: {e}"))?;
    // 3. Align. Android 11+ refuses unaligned resources.arsc, so warn loudly.
    let aligned_ok = Command::new(tool("zipalign"))
        .args(["-f", "-p", "4"])
        .arg(&unaligned)
        .arg(&aligned)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !aligned_ok {
        eprintln!("warning: zipalign is not available; the APK may not install on Android 11+");
    }
    // 4. Sign.
    let (ks, pass) = keystore(&work)?;
    run_cmd(
        Command::new(tool("apksigner"))
            .args(["sign", "--ks"])
            .arg(&ks)
            .arg("--ks-pass")
            .arg(format!("pass:{pass}"))
            .arg("--key-pass")
            .arg(format!("pass:{pass}"))
            .arg("--out")
            .arg(&apk)
            .arg(if aligned_ok { &aligned } else { &unaligned }),
    )?;
    Ok(apk)
}
