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
    if env::var("CARGO_CFG_TARGET_OS")? == "macos"
        && let Some(dir) = env::var_os("LIBMPV_DIR").map(PathBuf::from)
    {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
    if let Some(id) = discord_application()? {
        println!("cargo:rustc-env=DISCORD_APPLICATION_ID={id}");
    }
    tauri_build::build();
    Ok(())
}

/// Из переменной окружения или из `.env` в корне репозитория. Без номера сборка обходится без Discord.
fn discord_application() -> Result<Option<String>, Box<dyn Error>> {
    const NAME: &str = "DISCORD_APPLICATION_ID";
    println!("cargo:rerun-if-env-changed={NAME}");
    let file = Path::new("../../.env");
    let mut id = env::var(NAME).unwrap_or_default();
    if file.is_file() {
        println!("cargo:rerun-if-changed={}", file.display());
        if id.is_empty() {
            let text = fs::read_to_string(file)?;
            let found =
                text.lines().find_map(|line| line.trim().strip_prefix(NAME)?.trim_start().strip_prefix('='));
            id = found.unwrap_or_default().to_owned();
        }
    }
    let id = id.trim();
    if !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("{NAME}: нужно только число").into());
    }
    Ok(Some(id.to_owned()).filter(|id| !id.is_empty()))
}
