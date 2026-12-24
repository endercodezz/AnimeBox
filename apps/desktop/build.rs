use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-env-changed=LIBMPV_DIR");
    if env::var("CARGO_CFG_TARGET_OS")? == "windows"
        && let Some(dir) = env::var_os("LIBMPV_DIR").map(PathBuf::from)
    {
        let out = PathBuf::from(env::var("OUT_DIR")?);
        fs::copy(dir.join("libmpv.dll.a"), out.join("mpv.lib"))?;
        println!("cargo:rustc-link-search=native={}", out.display());

        // DLL нужна рядом с exe и в OUT_DIR: его cargo добавляет в PATH для `cargo test`.
        // Глубина OUT_DIR зависит от версии cargo, поэтому ищем папку профиля по `build`.
        let profile = out
            .ancestors()
            .find(|folder| folder.ends_with("build"))
            .and_then(Path::parent)
            .ok_or("неожиданный OUT_DIR")?;
        for folder in [profile, &out] {
            fs::copy(dir.join("libmpv-2.dll"), folder.join("libmpv-2.dll"))?;
        }
    }
    tauri_build::build();
    Ok(())
}
