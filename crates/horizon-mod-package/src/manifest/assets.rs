//! `[[assets.fetch]]`: a content mod's assets taken from a remote file pinned by hash.
//!
//! Many mods license their code and their assets differently: a port may reuse the code but
//! not ship the textures, models and sounds. Such a mod names the original file by its SHA-512
//! (and size) and the paths to take from it; the file lives once in a content-addressed store
//! (docs/modding/src/reference/manifest.md) and its taken assets layer under the mod's own.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
};

/// The most a fetched file may weigh (512 MiB), as a port pipeline jar is bounded.
pub const MAX_FETCH: u64 = 512 << 20;
/// The most `[[assets.fetch]]` entries one manifest may list.
pub const MAX_FETCHES: usize = 64;
/// The `[assets]` table, holding the hash-pinned files the mod's assets come from.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Assets {
    /// The remote files, in layer order (later entries above earlier ones).
    #[serde(default)]
    pub fetch: Vec<AssetsFetch>,
}

impl Assets {
    /// Refuses a manifest that lists the same file twice (combine the take lists instead) or
    /// more entries than [`MAX_FETCHES`].
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.fetch.len() > MAX_FETCHES {
            return Err(format!(
                "{MANIFEST}: at most {MAX_FETCHES} [[assets.fetch]] entries; this one has {}",
                self.fetch.len()
            ));
        }
        let mut seen: BTreeMap<&str, &AssetsFetch> = BTreeMap::new();
        for fetch in &self.fetch {
            if let Some(first) = seen.get(fetch.sha512.as_str()) {
                if first.url != fetch.url || first.size != fetch.size {
                    return Err(format!(
                        "{MANIFEST}: [[assets.fetch]] lists sha512 {} as both {} ({} bytes) and {} ({} bytes); one file has one address and size",
                        fetch.sha512, first.url, first.size, fetch.url, fetch.size
                    ));
                }
                return Err(format!(
                    "{MANIFEST}: [[assets.fetch]] lists sha512 {} twice; combine their take lists into one entry",
                    fetch.sha512
                ));
            }
            seen.insert(&fetch.sha512, fetch);
        }
        Ok(())
    }
}

const MANIFEST: &str = super::MANIFEST;

/// One `[[assets.fetch]]` entry: a remote file, its exact hash and size, and the paths taken
/// from it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "Fields")]
pub struct AssetsFetch {
    url: String,
    sha512: String,
    size: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    take: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    url: String,
    sha512: String,
    size: u64,
    #[serde(default)]
    take: Vec<String>,
}

impl TryFrom<Fields> for AssetsFetch {
    type Error = String;

    fn try_from(fields: Fields) -> Result<Self, Self::Error> {
        Self::new(fields.url, fields.sha512, fields.size)?.with_take(fields.take)
    }
}

/// A pinned download address: `https` with a host, no port and no user info. Which hosts are
/// trusted is the caller's policy, not the reader's.
fn checked_url(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("[[assets.fetch]] url {url:?} must be https://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() || authority.contains(['@', ':']) {
        return Err(format!(
            "[[assets.fetch]] url {url:?} must be https://<host>/<path>, with no port or user info"
        ));
    }
    Ok(())
}

impl AssetsFetch {
    /// A fetch of `size` bytes at `sha512` from `url`, taking the whole file's assets until
    /// [`Self::with_take`] narrows it.
    pub fn new(url: String, sha512: String, size: u64) -> Result<Self, String> {
        checked_url(&url)?;
        super::wasm::sha512_hex(&sha512).map_err(|e| format!("[[assets.fetch]] sha512 {e}"))?;
        if size == 0 || size > MAX_FETCH {
            return Err(format!(
                "[[assets.fetch]] size {size} is not 1 to {MAX_FETCH} bytes"
            ));
        }
        Ok(Self {
            url,
            sha512,
            size,
            take: Vec::new(),
        })
    }

    /// The address this file is downloaded from.
    pub fn url(&self) -> &str {
        &self.url
    }
    /// The host this file is downloaded from: the address's authority, which the caller checks
    /// against its trusted-host policy.
    pub fn host(&self) -> &str {
        let rest = self.url.strip_prefix("https://").unwrap_or(&self.url);
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        &rest[..end]
    }
    /// The exact file's SHA-512, 128 lowercase hex digits.
    pub fn sha512(&self) -> &str {
        &self.sha512
    }
    /// The exact file's size in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }
    /// The path prefixes taken from the file; empty takes all of its assets.
    pub fn take(&self) -> &[String] {
        &self.take
    }

    /// This file's identity: address, hash and size; the take is a mod's view of it.
    pub fn identity(&self) -> Self {
        Self {
            take: Vec::new(),
            ..self.clone()
        }
    }

    /// Keeps only the files under `take`, validated: each entry is `assets/<namespace>` or
    /// deeper, a plain path with no glob character, and no entry is repeated or already
    /// covered by another. Assets only: a fetch never layers `data/` (use `[[jar]]` for data).
    pub fn with_take(mut self, take: Vec<String>) -> Result<Self, String> {
        if take.is_empty() {
            return Err(
                "[[assets.fetch]] take is empty; name the assets/<namespace> prefixes it takes"
                    .into(),
            );
        }
        for entry in &take {
            let segments: Vec<&str> = entry.split('/').collect();
            if segments.first() != Some(&"assets") || segments.len() < 2 {
                return Err(format!(
                    "[[assets.fetch]] take entry {entry:?} must start with assets/<namespace>"
                ));
            }
            if segments
                .iter()
                .any(|segment| segment.is_empty() || matches!(*segment, "." | ".."))
                || entry.contains(['\\', '*', '?', '[', ']', '{', '}'])
            {
                return Err(format!(
                    "[[assets.fetch]] take entry {entry:?} must be a plain path prefix: no leading, trailing or doubled '/', '.' or '..' segments, '\\' or glob characters"
                ));
            }
        }
        // A set, not every pair: duplicates show on insert, and each entry checks its
        // own ancestor prefixes, which finds a covering entry in either order.
        {
            let mut seen = BTreeSet::new();
            for entry in &take {
                if !seen.insert(entry.as_str()) {
                    return Err(format!("[[assets.fetch]] take lists {entry:?} twice"));
                }
            }
            for entry in &take {
                for (index, _) in entry.match_indices('/') {
                    let prefix = &entry[..index];
                    if seen.contains(prefix) {
                        return Err(format!(
                            "[[assets.fetch]] take entry {entry:?} is already covered by {prefix:?}"
                        ));
                    }
                }
            }
        }
        self.take = take;
        Ok(self)
    }

    /// Whether the layer keeps the file `path`: every file without `take`, else a file at or
    /// under one of its entries, whole segment by whole segment and case sensitively.
    pub fn takes(&self, path: &str) -> bool {
        self.take.is_empty() || self.take.iter().any(|entry| covers(entry, path))
    }

    /// The exact file's path in the content-addressed store: named by its SHA-512, so two
    /// mods taking different parts of one file share one copy.
    pub fn cache_path(&self, store: &Path) -> PathBuf {
        store.join(&self.sha512)
    }

    /// Checks the file at `path` against this entry: it is there, is `size` bytes, and hashes
    /// to `sha512`. The size is checked first, so a wrong file is never read whole.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn verify(&self, path: &Path) -> Result<(), FetchError> {
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                return Err(FetchError::Missing {
                    path: path.to_owned(),
                    sha512: self.sha512.clone(),
                    size: self.size,
                });
            }
            Err(source) => {
                return Err(FetchError::Io {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        if !metadata.is_file() {
            return Err(FetchError::NotAFile {
                path: path.to_owned(),
            });
        }
        if metadata.len() != self.size {
            return Err(FetchError::Size {
                path: path.to_owned(),
                expected: self.size,
                actual: metadata.len(),
            });
        }
        let actual = hash_file(path)?;
        if actual != self.sha512 {
            return Err(FetchError::Hash {
                path: path.to_owned(),
                expected: self.sha512.clone(),
                actual,
            });
        }
        Ok(())
    }

    /// Stages `source` in `store`, verifying it against this entry: a downloader writes the
    /// bytes it got, and a size or hash mismatch is refused before the file is kept.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn stage(&self, source: &Path, store: &Path) -> Result<PathBuf, FetchError> {
        let dest = self.cache_path(store);
        if dest.is_file() && self.verify(&dest).is_ok() {
            return Ok(dest);
        }
        self.verify(source)?;
        std::fs::create_dir_all(store).map_err(|source| FetchError::Io {
            path: store.to_owned(),
            source,
        })?;
        let partial = store.join(format!("{}.{}.partial", self.sha512, std::process::id()));
        let staged = (|| {
            std::fs::copy(source, &partial).map_err(|source| FetchError::Io {
                path: partial.clone(),
                source,
            })?;
            self.verify(&partial)?;
            std::fs::rename(&partial, &dest).map_err(|source| FetchError::Io {
                path: dest.clone(),
                source,
            })
        })();
        if staged.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        staged.map(|()| dest)
    }

    /// This entry resolved from `store`: the file checked, then the assets it contributes,
    /// each checked as content of `manifest` (owned namespace, plain path, under the mod's
    /// limits).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn resolve(
        &self,
        store: &Path,
        manifest: &super::Manifest,
    ) -> Result<FetchLayer, FetchError> {
        let path = self.cache_path(store);
        self.verify(&path)?;
        let file = std::fs::File::open(&path).map_err(|source| FetchError::Io {
            path: path.clone(),
            source,
        })?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| FetchError::Archive {
            path: path.clone(),
            reason: e.to_string(),
        })?;
        let mut files = Vec::new();
        let mut total = 0u64;
        let max_files = crate::content::max_files();
        for i in 0..archive.len() {
            let entry = archive.by_index(i).map_err(|e| FetchError::Archive {
                path: path.clone(),
                reason: e.to_string(),
            })?;
            if entry.is_dir() {
                continue;
            }
            let name = entry
                .name()
                .map_err(|e| FetchError::Archive {
                    path: path.clone(),
                    reason: e.to_string(),
                })?
                .into_owned();
            // The loader reads a backslash as `/`: an entry that would index under a
            // taken name must not be one resolution never checked.
            if name.contains('\\') && self.takes(&name.replace('\\', "/")) {
                return Err(FetchError::Archive {
                    path: path.clone(),
                    reason: format!(
                        "entry {name:?} uses a backslash, which the loader reads as a path separator"
                    ),
                });
            }
            if !self.takes(&name) {
                continue;
            }
            if !name.starts_with("assets/") {
                return Err(FetchError::Foreign {
                    path: path.clone(),
                    name,
                    why: "a fetch layers assets/ only".into(),
                });
            }
            crate::content::check_path(&name).map_err(|why| FetchError::Foreign {
                path: path.clone(),
                name: name.clone(),
                why,
            })?;
            crate::content::check_namespace(&name, manifest).map_err(|why| {
                FetchError::Foreign {
                    path: path.clone(),
                    name: name.clone(),
                    why,
                }
            })?;
            if entry.size() > crate::content::MAX_FILE {
                return Err(FetchError::Limit {
                    path: path.clone(),
                    why: format!("{name} is over {} MiB", crate::content::MAX_FILE >> 20),
                });
            }
            total += entry.size();
            if files.len() >= max_files || total > crate::content::MAX_TOTAL {
                return Err(FetchError::Limit {
                    path: path.clone(),
                    why: "the taken assets are over the content limits".into(),
                });
            }
            files.push(name);
        }
        for entry in &self.take {
            if !files.iter().any(|name| covers(entry, name)) {
                return Err(FetchError::EmptyTake {
                    path: path.clone(),
                    entry: entry.clone(),
                });
            }
        }
        files.sort();
        files.dedup();
        Ok(FetchLayer {
            path,
            sha512: self.sha512.clone(),
            take: self.take.clone(),
            files,
        })
    }
}

/// Whether `prefix` names `path` itself or a folder holding it, segment by segment.
fn covers(prefix: &str, path: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The SHA-512 of a file, streaming it.
#[cfg(not(target_arch = "wasm32"))]
fn hash_file(path: &Path) -> Result<String, FetchError> {
    use sha2::{Digest, Sha512};
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|source| FetchError::Io {
        path: path.to_owned(),
        source,
    })?;
    let mut hasher = Sha512::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|source| FetchError::Io {
            path: path.to_owned(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// A fetch resolved from the store: where the file is and what it contributes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchLayer {
    path: PathBuf,
    sha512: String,
    take: Vec<String>,
    files: Vec<String>,
}

impl FetchLayer {
    /// The file in the store.
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// The file's SHA-512, its name in the store.
    pub fn sha512(&self) -> &str {
        &self.sha512
    }
    /// The prefixes taken from it.
    pub fn take(&self) -> &[String] {
        &self.take
    }
    /// The assets it contributes, sorted.
    pub fn files(&self) -> &[String] {
        &self.files
    }
}

/// One exact file and every mod requiring it, in load order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchRequirement {
    pub owners: Vec<String>,
    pub fetch: AssetsFetch,
}

/// A hash cannot name two different files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchConflict {
    pub first: AssetsFetch,
    pub second: AssetsFetch,
}

impl fmt::Display for FetchConflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} bytes from {} != {} bytes from {}",
            self.first.sha512, self.first.size, self.first.url, self.second.size, self.second.url
        )
    }
}
impl std::error::Error for FetchConflict {}

/// Collect exact files once, preserving all owning mod ids in input load order.
pub fn collect_fetches<'a>(
    mods: impl IntoIterator<Item = (&'a str, &'a [AssetsFetch])>,
) -> Result<Vec<FetchRequirement>, Box<FetchConflict>> {
    let mut by_hash: BTreeMap<&str, FetchRequirement> = BTreeMap::new();
    for (owner, fetches) in mods {
        for fetch in fetches {
            if let Some(first) = by_hash.get_mut(fetch.sha512.as_str()) {
                if first.fetch.identity() != fetch.identity() {
                    return Err(Box::new(FetchConflict {
                        first: first.fetch.clone(),
                        second: fetch.identity(),
                    }));
                }
                if !first.owners.iter().any(|id| id == owner) {
                    first.owners.push(owner.to_owned());
                }
            } else {
                by_hash.insert(
                    &fetch.sha512,
                    FetchRequirement {
                        owners: vec![owner.to_owned()],
                        fetch: fetch.identity(),
                    },
                );
            }
        }
    }
    Ok(by_hash.into_values().collect())
}

/// One missing file, shared by launcher preparation and game refusals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingFetch {
    pub owners: Vec<String>,
    pub fetch: AssetsFetch,
    pub path: PathBuf,
}

impl fmt::Display for MissingFetch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: assets.fetch {} ({} bytes) from {}: {} is missing; download it again",
            self.owners.join(", "),
            self.fetch.sha512,
            self.fetch.size,
            self.fetch.url,
            self.path.display()
        )
    }
}
impl std::error::Error for MissingFetch {}

/// Missing exact files in the store, with every requiring mod retained.
pub fn missing_fetches(
    store: &Path,
    requirements: &[FetchRequirement],
) -> std::io::Result<Vec<MissingFetch>> {
    let mut missing = Vec::new();
    for requirement in requirements {
        let path = requirement.fetch.cache_path(store);
        match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    path.display().to_string(),
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(MissingFetch {
                    owners: requirement.owners.clone(),
                    fetch: requirement.fetch.clone(),
                    path,
                });
            }
            Err(error) => {
                return Err(std::io::Error::new(
                    error.kind(),
                    format!("{}: {error}", path.display()),
                ));
            }
        }
    }
    Ok(missing)
}

/// Why a fetched file cannot be used.
#[derive(Debug)]
pub enum FetchError {
    /// The file is not in the store.
    Missing {
        path: PathBuf,
        sha512: String,
        size: u64,
    },
    /// The path is not a regular file.
    NotAFile { path: PathBuf },
    /// The file is not the declared size.
    Size {
        path: PathBuf,
        expected: u64,
        actual: u64,
    },
    /// The file's bytes do not hash to the declared SHA-512.
    Hash {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    /// The file could not be read.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The file is not a readable archive.
    Archive { path: PathBuf, reason: String },
    /// A `take` entry matches no file in the archive.
    EmptyTake { path: PathBuf, entry: String },
    /// A taken file is not this mod's content.
    Foreign {
        path: PathBuf,
        name: String,
        why: String,
    },
    /// The taken assets are over the mod content limits.
    Limit { path: PathBuf, why: String },
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { path, sha512, size } => write!(
                f,
                "{}: fetched asset file is missing (sha512 {sha512}, {size} bytes); download it again",
                path.display()
            ),
            Self::NotAFile { path } => write!(f, "{}: not a regular file", path.display()),
            Self::Size {
                path,
                expected,
                actual,
            } => write!(
                f,
                "{}: fetched asset file is {actual} bytes, not the declared {expected}; refusing it",
                path.display()
            ),
            Self::Hash {
                path,
                expected,
                actual,
            } => write!(
                f,
                "{}: fetched asset file has sha512 {actual}, not the declared {expected}; refusing it",
                path.display()
            ),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Archive { path, reason } => {
                write!(f, "{}: not a readable archive: {reason}", path.display())
            }
            Self::EmptyTake { path, entry } => write!(
                f,
                "{}: take entry {entry:?} matches no file in the fetched archive",
                path.display()
            ),
            Self::Foreign { path, name, why } => {
                write!(f, "{}: {name}: {why}", path.display())
            }
            Self::Limit { path, why } => write!(f, "{}: {why}", path.display()),
        }
    }
}
impl std::error::Error for FetchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str =
        "id='ruby'\nname='Ruby'\nversion='1.0.0'\napi='0.2'\ncapabilities=['registries']\n";

    fn manifest(extra: &str) -> crate::Manifest {
        crate::Manifest::parse(&format!("{BASE}{extra}")).unwrap()
    }

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default();
            for (name, bytes) in entries {
                zip.start_file(*name, options).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
        }
        buffer.into_inner()
    }

    fn staged(bytes: &[u8], take: Vec<String>, store: &Path) -> AssetsFetch {
        let sha512 = crate::manifest::sha512_of(bytes);
        let entry = AssetsFetch {
            url: "https://cdn.modrinth.com/data/create/versions/1/create.jar".into(),
            sha512,
            size: bytes.len() as u64,
            take: Vec::new(),
        }
        .with_take(take)
        .unwrap();
        let source = store.with_extension("source");
        std::fs::write(&source, bytes).unwrap();
        entry.stage(&source, store).unwrap();
        entry
    }

    #[test]
    fn a_manifest_without_assets_lists_nothing() {
        let m = manifest("");
        assert!(m.assets.fetch.is_empty());
    }

    #[test]
    fn fetch_entries_are_validated() {
        let hash = "a".repeat(128);
        let entry = |url: &str, sha: &str, size: u64, take: &str| {
            format!("[[assets.fetch]]\nurl={url:?}\nsha512={sha:?}\nsize={size}\ntake=[{take:?}]\n")
        };
        let ok = entry(
            "https://cdn.modrinth.com/data/create/versions/1/create.jar",
            &hash,
            19,
            "assets/create",
        );
        let m = manifest(&ok);
        assert_eq!(m.assets.fetch.len(), 1);
        assert_eq!(
            m.assets.fetch[0].take().to_vec(),
            ["assets/create".to_string()]
        );
        // The reader checks the address's shape, not its host: that is the caller's policy.
        let plain = manifest(&entry(
            "https://example.com/x.jar",
            &hash,
            19,
            "assets/create",
        ));
        assert_eq!(plain.assets.fetch[0].host(), "example.com");
        for bad in [
            entry("http://cdn.modrinth.com/x.jar", &hash, 19, "assets/create"),
            entry(
                "https://cdn.modrinth.com:8443/x.jar",
                &hash,
                19,
                "assets/create",
            ),
            entry(
                "https://user@cdn.modrinth.com/x.jar",
                &hash,
                19,
                "assets/create",
            ),
            entry(
                "https://cdn.modrinth.com/x.jar",
                &"A".repeat(128),
                19,
                "assets/create",
            ),
            entry("https://cdn.modrinth.com/x.jar", &hash, 0, "assets/create"),
            entry("https://cdn.modrinth.com/x.jar", &hash, 19, "data/create"),
            entry("https://cdn.modrinth.com/x.jar", &hash, 19, "assets"),
            entry(
                "https://cdn.modrinth.com/x.jar",
                &hash,
                19,
                "assets/create/*",
            ),
        ] {
            assert!(
                crate::Manifest::parse(&format!("{BASE}{bad}")).is_err(),
                "accepted {bad}"
            );
        }
        // A fetch names what it takes: the whole file is never layered.
        let no_take = format!(
            "[[assets.fetch]]\nurl=\"https://cdn.modrinth.com/x.jar\"\nsha512={hash:?}\nsize=19\n"
        );
        assert!(crate::Manifest::parse(&format!("{BASE}{no_take}")).is_err());
        assert!(crate::Manifest::parse(&format!("{BASE}{ok}{ok}")).is_err());
    }

    #[test]
    fn take_entries_may_not_repeat_or_nest() {
        let fetch = || AssetsFetch {
            url: "https://cdn.modrinth.com/one.jar".into(),
            sha512: "a".repeat(128),
            size: 4,
            take: Vec::new(),
        };
        for bad in [
            vec!["assets/ruby".to_string(), "assets/ruby".to_string()],
            vec!["assets/ruby".to_string(), "assets/ruby/lang".to_string()],
            vec!["assets/ruby/lang".to_string(), "assets/ruby".to_string()],
        ] {
            assert!(fetch().with_take(bad.clone()).is_err(), "accepted {bad:?}");
        }
        // A shared prefix that is not a whole segment covers nothing.
        assert!(
            fetch()
                .with_take(vec!["assets/ruby".into(), "assets/rub".into()])
                .is_ok()
        );
    }

    #[test]
    fn fetched_archives_refuse_a_backslash_entry() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("assets");
        // The loader reads the second name as the first: one path, two entries.
        let bytes = zip_bytes(&[
            ("assets/ruby/lang/en_us.json", b"{}"),
            (r"assets\ruby\lang\en_us.json", b"x"),
        ]);
        let fetch = staged(&bytes, vec!["assets/ruby".into()], &store);
        let m = manifest("");
        assert!(matches!(
            fetch.resolve(&store, &m),
            Err(FetchError::Archive { .. })
        ));
    }

    #[test]
    fn taken_assets_resolve_from_the_store_and_bad_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("assets");
        let bytes = zip_bytes(&[
            ("assets/ruby/textures/block/cog.png", b"png"),
            ("assets/ruby/lang/en_us.json", b"{}"),
            ("assets/other/textures/block/x.png", b"x"),
            ("data/ruby/recipe/x.json", b"{}"),
        ]);
        let fetch = staged(&bytes, vec!["assets/ruby".into()], &store);
        let m = manifest("");
        let layer = fetch.resolve(&store, &m).unwrap();
        assert_eq!(
            layer.files().to_vec(),
            [
                "assets/ruby/lang/en_us.json".to_string(),
                "assets/ruby/textures/block/cog.png".to_string()
            ]
        );
        assert_eq!(layer.path(), fetch.cache_path(&store).as_path());

        // A take matching nothing, a foreign namespace and a bad file are refused.
        let empty = staged(&bytes, vec!["assets/ruby/models".into()], &store);
        assert!(matches!(
            empty.resolve(&store, &m),
            Err(FetchError::EmptyTake { .. })
        ));
        let foreign = staged(&bytes, vec!["assets/other".into()], &store);
        assert!(matches!(
            foreign.resolve(&store, &m),
            Err(FetchError::Foreign { .. })
        ));
        let mut wrong = fetch.clone();
        wrong.size += 1;
        assert!(matches!(
            wrong.verify(&fetch.cache_path(&store)),
            Err(FetchError::Size { .. })
        ));
        let mut wrong = fetch.clone();
        wrong.sha512 = "b".repeat(128);
        assert!(matches!(
            wrong.verify(&fetch.cache_path(&store)),
            Err(FetchError::Hash { .. })
        ));
        let elsewhere = dir.path().join("elsewhere");
        assert!(matches!(
            fetch.resolve(&elsewhere, &m),
            Err(FetchError::Missing { .. })
        ));
    }

    #[test]
    fn shared_files_collect_owners_and_conflicts_on_identity() {
        let hash = "a".repeat(128);
        let entry = |url: &str, size: u64| AssetsFetch {
            url: url.into(),
            sha512: hash.clone(),
            size,
            take: Vec::new(),
        };
        let one = entry("https://cdn.modrinth.com/one.jar", 4);
        let same = one.identity();
        let requirements = collect_fetches([("alpha", &[one][..]), ("beta", &[same][..])]).unwrap();
        assert_eq!(requirements.len(), 1);
        assert_eq!(requirements[0].owners, ["alpha", "beta"]);

        let first = [entry("https://cdn.modrinth.com/one.jar", 4)];
        let other = [entry("https://cdn.modrinth.com/two.jar", 4)];
        assert!(collect_fetches([("alpha", &first[..]), ("beta", &other[..])]).is_err());
    }

    #[test]
    fn content_reads_fetched_assets_from_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let mod_dir = dir.path().join("mod");
        std::fs::create_dir_all(mod_dir.join("assets/ruby/lang")).unwrap();
        std::fs::write(mod_dir.join("assets/ruby/lang/en_us.json"), b"{}").unwrap();
        let store = dir.path().join("assets");
        let bytes = zip_bytes(&[("assets/create/textures/block/cog.png", b"png")]);
        let source = dir.path().join("create.jar");
        std::fs::write(&source, &bytes).unwrap();
        let fetch = AssetsFetch {
            url: "https://cdn.modrinth.com/data/create/versions/1/create.jar".into(),
            sha512: crate::manifest::sha512_of(&bytes),
            size: bytes.len() as u64,
            take: Vec::new(),
        }
        .with_take(vec!["assets/create".into()])
        .unwrap();
        let text = format!(
            "{}namespaces=['create']\n{}",
            BASE,
            toml::to_string(&fetch)
                .map(|entry| format!("[[assets.fetch]]\n{entry}"))
                .unwrap()
        );
        let manifest = crate::Manifest::parse(&text).unwrap();
        fetch.stage(&source, &store).unwrap();

        let content =
            crate::Content::read_declaring_with_store(&mod_dir, &manifest, &[], &store).unwrap();
        assert_eq!(content.fetched().len(), 1);
        assert_eq!(
            content.fetched()[0].files().to_vec(),
            ["assets/create/textures/block/cog.png".to_string()]
        );
        // Without a store the same mod is refused, not silently read without its assets.
        assert!(
            crate::Content::read(&mod_dir, &manifest)
                .unwrap_err()
                .contains("asset store")
        );

        // A file missing from the store is left out: the mod still loads.
        std::fs::remove_file(fetch.cache_path(&store)).unwrap();
        let content =
            crate::Content::read_declaring_with_store(&mod_dir, &manifest, &[], &store).unwrap();
        assert!(content.fetched().is_empty());
    }
    #[test]
    fn missing_files_name_their_owners_and_path() {
        let dir = tempfile::tempdir().unwrap();
        let fetch = AssetsFetch {
            url: "https://cdn.modrinth.com/one.jar".into(),
            sha512: "a".repeat(128),
            size: 4,
            take: Vec::new(),
        };
        let requirements = collect_fetches([("alpha", &[fetch][..])]).unwrap();
        let missing = missing_fetches(dir.path(), &requirements).unwrap();
        assert_eq!(missing.len(), 1);
        let text = missing[0].to_string();
        assert!(text.contains("alpha") && text.contains(&"a".repeat(128)));
    }
}
