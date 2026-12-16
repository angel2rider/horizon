//! Add a hash-pinned remote asset file as a content mod's external assets.
use horizon_mod_package::{
    Manifest,
    manifest::{AssetsFetch, MANIFEST, sha512_of},
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const USAGE: &str = "usage: cargo horizon-mod use-assets <path> --url <https://…> --take <prefix> [--take <prefix>]...";

/// The game's asset store: `<game home>/assets`, beside the jar store.
pub fn default_asset_store() -> PathBuf {
    crate::jar::default_jar_store().with_file_name("assets")
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some((path, rest)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let mut take = Vec::new();
    let mut url = None;
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        match (arg.as_str(), rest.next()) {
            ("--take", Some(prefix)) => take.push(prefix.clone()),
            ("--url", Some(address)) => {
                if url.is_some() {
                    return Err("--url given more than once".into());
                }
                url = Some(address.clone());
            }
            _ => return Err(USAGE.into()),
        }
    }
    let Some(url) = url else {
        return Err(format!(
            "{USAGE}\n--url names where the file is downloaded from"
        ));
    };
    if take.is_empty() {
        return Err(format!(
            "{USAGE}\n--take names the assets/<namespace> prefixes to take; give at least one"
        ));
    }
    use_assets_in(
        Path::new("."),
        Path::new(path),
        take,
        url,
        &default_asset_store(),
    )
}

fn use_assets_in(
    mod_dir: &Path,
    path: &Path,
    take: Vec<String>,
    url: String,
    store: &Path,
) -> Result<(), String> {
    if take.is_empty() {
        return Err("use-assets needs at least one --take".into());
    }
    let manifest_path = mod_dir.join(MANIFEST);
    let text = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let manifest = Manifest::parse(&text)?;
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let size = bytes.len() as u64;
    let mut fetch = AssetsFetch::new(url, sha512_of(&bytes), size)?;
    if !horizon_addresses::CONTENT_ASSET_HOSTS.contains(&fetch.host()) {
        return Err(format!(
            "--url host {:?} is not one the player trusts; use one of {}",
            fetch.host(),
            horizon_addresses::CONTENT_ASSET_HOSTS.join(", ")
        ));
    }
    fetch = fetch.with_take(take)?;
    let names = archive_names(path)?;
    for entry in fetch.take() {
        let only = fetch.clone().with_take(vec![entry.clone()])?;
        if !names.iter().any(|name| only.takes(name)) {
            return Err(format!(
                "{}: take entry {entry:?} matches no file in the archive",
                path.display()
            ));
        }
    }
    for existing in &manifest.assets.fetch {
        if existing.sha512() == fetch.sha512() {
            return Err(format!(
                "{MANIFEST}: sha512 {} is already listed with take {:?}; edit its entry to change what it takes",
                fetch.sha512(),
                existing.take()
            ));
        }
    }
    let entry = toml::to_string(&fetch).map_err(|e| e.to_string())?;
    let candidate = format!("{text}\n[[assets.fetch]]\n{entry}");
    Manifest::parse(&candidate).map_err(|e| {
        format!(
            "{MANIFEST}: cannot append an assets.fetch entry; use [[assets.fetch]] tables rather than an inline assets array: {e}"
        )
    })?;
    let staged = fetch.stage(path, store).map_err(|e| e.to_string())?;
    // What the loader will mount: the take selects this mod's own assets, checked
    // against the staged file before the manifest names them.
    fetch.resolve(store, &manifest).map_err(|e| e.to_string())?;
    let partial = manifest_path.with_extension(format!("toml.{}.partial", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(|e| format!("{}: {e}", partial.display()))?;
    let result = (|| -> io::Result<()> {
        file.write_all(candidate.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&partial, &manifest_path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result.map_err(|e| format!("{MANIFEST}: {e}"))?;
    println!(
        "Added assets.fetch {} from {} (staged at {})",
        fetch.sha512(),
        fetch.url(),
        staged.display()
    );
    Ok(())
}

/// Every file name in the archive at `path`.
fn archive_names(path: &Path) -> Result<Vec<String>, String> {
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let file = fs::File::open(path).map_err(|e| error(&e))?;
    let archive = zip::ZipArchive::new(file).map_err(|e| error(&e))?;
    let mut names = archive
        .file_names()
        .map(|name| name.map(|name| name.into_owned()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| error(&e))?;
    // A directory entry holds nothing, so a take that matches only one keeps nothing.
    names.retain(|name| !name.ends_with('/'));
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_archive(path: &Path) {
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for name in [
            "assets/demo/textures/block/a.png",
            "assets/demo/lang/en_us.json",
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn use_assets_stages_the_file_and_appends_a_valid_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let mod_dir = tmp.path().join("mod");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::write(
            mod_dir.join(MANIFEST),
            "id = 'demo'\nname = 'Demo'\nversion = '0.1.0'\napi = '0.2'\ncapabilities = ['registries']\n",
        )
        .unwrap();
        let archive = tmp.path().join("original.jar");
        make_archive(&archive);
        let store = tmp.path().join("home/assets");
        let url = "https://cdn.modrinth.com/data/demo/versions/1/demo.jar";
        use_assets_in(
            &mod_dir,
            &archive,
            vec!["assets/demo".into()],
            url.into(),
            &store,
        )
        .unwrap();
        let manifest =
            Manifest::parse(&fs::read_to_string(mod_dir.join(MANIFEST)).unwrap()).unwrap();
        assert_eq!(manifest.assets.fetch.len(), 1);
        let cached = manifest.assets.fetch[0].cache_path(&store);
        assert_eq!(fs::read(&cached).unwrap(), fs::read(&archive).unwrap());

        // A take matching nothing is refused before the manifest changes.
        let before = fs::read_to_string(mod_dir.join(MANIFEST)).unwrap();
        let err = use_assets_in(
            &mod_dir,
            &archive,
            vec!["assets/none".into()],
            url.into(),
            &store,
        )
        .unwrap_err();
        assert!(err.contains("matches no file"), "{err}");
        assert_eq!(fs::read_to_string(mod_dir.join(MANIFEST)).unwrap(), before);

        // The same file is refused twice: edit the existing entry instead.
        let err = use_assets_in(
            &mod_dir,
            &archive,
            vec!["assets/demo/lang".into()],
            url.into(),
            &store,
        )
        .unwrap_err();
        assert!(err.contains("already listed"), "{err}");
    }

    #[test]
    fn use_assets_refuses_a_host_the_player_does_not_trust() {
        let tmp = tempfile::tempdir().unwrap();
        let mod_dir = tmp.path().join("mod");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::write(
            mod_dir.join(MANIFEST),
            "id = 'demo'\nname = 'Demo'\nversion = '0.1.0'\napi = '0.2'\ncapabilities = ['registries']\n",
        )
        .unwrap();
        let archive = tmp.path().join("original.jar");
        make_archive(&archive);
        let store = tmp.path().join("home/assets");
        let before = fs::read_to_string(mod_dir.join(MANIFEST)).unwrap();
        let err = use_assets_in(
            &mod_dir,
            &archive,
            vec!["assets/demo".into()],
            "https://example.com/demo.jar".into(),
            &store,
        )
        .unwrap_err();
        assert!(err.contains("not one the player trusts"), "{err}");
        assert_eq!(fs::read_to_string(mod_dir.join(MANIFEST)).unwrap(), before);
        assert!(!store.exists());
    }

    #[test]
    fn use_assets_refuses_a_take_outside_the_mods_namespaces() {
        let tmp = tempfile::tempdir().unwrap();
        let mod_dir = tmp.path().join("mod");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::write(
            mod_dir.join(MANIFEST),
            "id = 'demo'\nname = 'Demo'\nversion = '0.1.0'\napi = '0.2'\ncapabilities = ['registries']\n",
        )
        .unwrap();
        let archive = tmp.path().join("original.jar");
        let file = fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("assets/other/textures/a.png", options)
            .unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();
        let store = tmp.path().join("home/assets");
        let before = fs::read_to_string(mod_dir.join(MANIFEST)).unwrap();
        let err = use_assets_in(
            &mod_dir,
            &archive,
            vec!["assets/other".into()],
            "https://cdn.modrinth.com/data/demo/versions/2/demo.jar".into(),
            &store,
        )
        .unwrap_err();
        assert!(err.contains("namespaces"), "{err}");
        assert_eq!(fs::read_to_string(mod_dir.join(MANIFEST)).unwrap(), before);
    }
}
