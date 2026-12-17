use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=frontend/dist");
    println!("cargo:rerun-if-changed=src/capture/native.cpp");
    println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
    println!("cargo:rerun-if-env-changed=CXX");
    let package = ["opencv5", "opencv4"]
        .into_iter()
        .find(|package| {
            Command::new("pkg-config")
                .args(["--exists", package])
                .status()
                .is_ok_and(|s| s.success())
        })
        .expect("install OpenCV and pkg-config (macOS: bash scripts/install-opencv-macos.sh)");
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs-only-L", package])
        .output()
        .unwrap();
    assert!(flags.status.success(), "pkg-config could not locate OpenCV");
    let flags = String::from_utf8(flags.stdout).unwrap();
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let object = output.join("capture.o");
    let mut compiler = Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()));
    compiler.args(["-std=c++17", "-O2", "-fPIC"]);
    for flag in flags.split_whitespace() {
        if let Some(dir) = flag.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={dir}");
        } else {
            compiler.arg(flag);
        }
    }
    let flow = env::var_os("CARGO_FEATURE_FLOW").is_some();
    if flow {
        println!("cargo:rerun-if-changed=src/vision/flow.cpp");
        println!("cargo:rustc-link-lib=opencv_video");
        if package == "opencv5" {
            println!("cargo:rustc-link-lib=opencv_features");
        }
    }
    assert!(
        compiler
            .args(["-c", "src/capture/native.cpp", "-o"])
            .arg(&object)
            .status()
            .unwrap()
            .success(),
        "OpenCV adapter compilation failed"
    );
    println!("cargo:rerun-if-env-changed=AR");
    let archive = output.join("liblumo_capture.a");
    let mut archiver = Command::new(env::var_os("AR").unwrap_or_else(|| "ar".into()));
    archiver.arg("crs").arg(archive).arg(object);
    if flow {
        let adapter = output.join("flow.o");
        assert!(
            Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
                .args(["-std=c++17", "-O2", "-fPIC"])
                .args(flags.split_whitespace().filter(|f| !f.starts_with("-L")))
                .args(["-c", "src/vision/flow.cpp", "-o"])
                .arg(&adapter)
                .status()
                .unwrap()
                .success()
        );
        archiver.arg(adapter);
    }
    println!("cargo:rerun-if-changed=src/capture/macos.mm");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let adapter = output.join("capture-macos.o");
        assert!(
            Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
                .args([
                    "-std=c++17",
                    "-O2",
                    "-fobjc-arc",
                    "-c",
                    "src/capture/macos.mm",
                    "-o"
                ])
                .arg(&adapter)
                .status()
                .unwrap()
                .success(),
            "AVFoundation adapter compilation failed"
        );
        archiver.arg(adapter);
        let plist = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("src/capture/Info.plist");
        println!("cargo:rerun-if-changed=src/capture/Info.plist");
        println!(
            "cargo:rustc-link-arg=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            plist.display()
        );
        for framework in ["AVFoundation", "Foundation", "CoreMedia"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    assert!(
        archiver.status().unwrap().success(),
        "could not archive capture adapter"
    );
    println!("cargo:rustc-link-search=native={}", output.display());
    println!("cargo:rustc-link-lib=static=lumo_capture");
    if package == "opencv5" {
        println!("cargo:rustc-link-lib=opencv_geometry");
    }
    for library in [
        "opencv_videoio",
        "opencv_imgcodecs",
        "opencv_imgproc",
        "opencv_core",
    ] {
        println!("cargo:rustc-link-lib={library}");
    }
    let runtime = if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        "c++"
    } else {
        "stdc++"
    };
    println!("cargo:rustc-link-lib={runtime}");
}
