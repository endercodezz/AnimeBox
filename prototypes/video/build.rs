use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-env-changed=LIBMPV_DIR");
    if env::var("CARGO_CFG_TARGET_OS")? == "windows"
        && let Some(dir) = env::var_os("LIBMPV_DIR").map(PathBuf::from)
    {
        let out = PathBuf::from(env::var("OUT_DIR")?);
        fs::copy(dir.join("libmpv.dll.a"), out.join("mpv.lib"))?;
        println!("cargo:rustc-link-search=native={}", out.display());

        // OUT_DIR = target/<профиль>/build/<пакет>/out, а DLL нужна рядом с exe. Тесты лежат в deps.
        let profile = out.ancestors().nth(3).ok_or("неожиданный OUT_DIR")?;
        for folder in [profile.to_path_buf(), profile.join("deps")] {
            fs::copy(dir.join("libmpv-2.dll"), folder.join("libmpv-2.dll"))?;
        }
    }
    tauri_build::build();
    Ok(())
}
