// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Autofill profiles: opt-in, local, encrypted, easy to erase.
//!
//! * Off by default. Nothing is written until the user turns it on.
//! * Each profile is its own file, `profiles/<id>.prp`, mode 0600 in a 0700
//!   folder, encrypted with ChaCha20-Poly1305.
//! * Each profile has its own random 256-bit key, kept in the desktop keyring
//!   (Secret Service, via libsecret), never on disk next to the file.
//! * Deleting a profile deletes its file AND its key. SSDs and copy-on-write
//!   filesystems can keep old copies of deleted files; without the key those
//!   leftovers are unreadable. This is "crypto-erase", and it's why deletion is
//!   permanent: the app itself can't bring a profile back either.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::RngCore;
use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 4] = b"PRP1";

/// The everyday fields people retype on every form. Users can add their own.
pub const STANDARD_KEYS: &[&str] = &[
    "Full name",
    "First name",
    "Last name",
    "Street address",
    "City",
    "State",
    "ZIP code",
    "Phone",
    "Email",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Ordered (key, value) pairs.
    pub fields: Vec<(String, String)>,
}

impl Profile {
    pub fn new(name: &str) -> Profile {
        Profile {
            id: new_id(),
            name: name.to_owned(),
            fields: STANDARD_KEYS
                .iter()
                .map(|k| (k.to_string(), String::new()))
                .collect(),
        }
    }

    /// The value to put in a form for this key.
    pub fn get(&self, key: &str) -> Option<String> {
        if key.eq_ignore_ascii_case(CITY_LINE) {
            let (c, s, z) = (
                self.saved("City")?,
                self.saved("State")?,
                self.saved("ZIP code")?,
            );
            return Some(format!("{c}, {s} {z}"));
        }
        self.saved(key).map(str::to_owned)
    }

    /// Keys that would fill something in.
    pub fn usable_keys(&self) -> Vec<String> {
        let mut k: Vec<String> = self
            .fields
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, _)| k.clone())
            .collect();
        if self.get(CITY_LINE).is_some() {
            k.push(CITY_LINE.to_owned());
        }
        k
    }

    fn saved(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        if let Some(slot) = self
            .fields
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
        {
            slot.1 = value.to_owned();
        } else {
            self.fields.push((key.to_owned(), value.to_owned()));
        }
    }
}

pub fn new_id() -> String {
    let mut b = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex(&b)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Where profile keys live. The real one is the desktop keyring; tests use memory.
pub trait KeyStore {
    fn put(&mut self, id: &str, key: &[u8; 32]) -> Result<(), String>;
    fn get(&self, id: &str) -> Result<Option<[u8; 32]>, String>;
    fn remove(&mut self, id: &str) -> Result<(), String>;
}

#[derive(Default)]
pub struct MemoryKeys(pub HashMap<String, [u8; 32]>);

impl KeyStore for MemoryKeys {
    fn put(&mut self, id: &str, key: &[u8; 32]) -> Result<(), String> {
        self.0.insert(id.into(), *key);
        Ok(())
    }
    fn get(&self, id: &str) -> Result<Option<[u8; 32]>, String> {
        Ok(self.0.get(id).copied())
    }
    fn remove(&mut self, id: &str) -> Result<(), String> {
        self.0.remove(id);
        Ok(())
    }
}

/// Keys in the Secret Service (GNOME Keyring, KWallet's Secret Service, or the
/// Flatpak secret portal), through libsecret.
pub struct Keyring {
    schema: libsecret::Schema,
}

impl Default for Keyring {
    fn default() -> Self {
        let mut attrs = HashMap::new();
        attrs.insert("profile_id", libsecret::SchemaAttributeType::String);
        Keyring {
            schema: libsecret::Schema::new(
                "io.github.the_cate_tech.PhosphorRead.Profile",
                libsecret::SchemaFlags::NONE,
                attrs,
            ),
        }
    }
}

impl KeyStore for Keyring {
    fn put(&mut self, id: &str, key: &[u8; 32]) -> Result<(), String> {
        let mut a = HashMap::new();
        a.insert("profile_id", id);
        libsecret::password_store_sync(
            Some(&self.schema),
            a,
            Some(libsecret::COLLECTION_DEFAULT),
            "Phosphor Read autofill profile key",
            &hex(key),
            gio::Cancellable::NONE,
        )
        .map_err(|e| keyring_err(&e))
    }

    fn get(&self, id: &str) -> Result<Option<[u8; 32]>, String> {
        let mut a = HashMap::new();
        a.insert("profile_id", id);
        let v = libsecret::password_lookup_sync(Some(&self.schema), a, gio::Cancellable::NONE)
            .map_err(|e| keyring_err(&e))?;
        Ok(v.and_then(|s| unhex(&s)).and_then(|b| b.try_into().ok()))
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        let mut a = HashMap::new();
        a.insert("profile_id", id);
        libsecret::password_clear_sync(Some(&self.schema), a, gio::Cancellable::NONE)
            .map_err(|e| keyring_err(&e))
    }
}

fn keyring_err(e: &glib::Error) -> String {
    format!(
        "The desktop keyring isn't available ({}). Autofill profiles need it so their \
         encryption keys never sit on disk next to your data. Unlock or install a keyring \
         (GNOME Keyring or KWallet) and try again.",
        e.message()
    )
}

pub struct Store<K: KeyStore> {
    dir: PathBuf,
    keys: K,
}

impl<K: KeyStore> Store<K> {
    pub fn new(dir: PathBuf, keys: K) -> Store<K> {
        Store { dir, keys }
    }

    pub fn default_dir() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from(".local/share"))
            .join("phosphor-read/profiles")
    }

    fn file(&self, id: &str) -> PathBuf {
        // ids are hex we generated; refuse anything else so a crafted id can't
        // walk out of the folder.
        let safe: String = id.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        self.dir.join(format!("{safe}.prp"))
    }

    fn ensure_dir(&self) -> Result<(), String> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(|e| e.to_string())?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700));
        Ok(())
    }

    pub fn save(&mut self, p: &Profile) -> Result<(), String> {
        self.ensure_dir()?;
        let key = match self.keys.get(&p.id)? {
            Some(k) => k,
            None => {
                let mut k = [0u8; 32];
                rand::rngs::OsRng.fill_bytes(&mut k);
                self.keys.put(&p.id, &k)?;
                k
            }
        };
        let plain = serde_json::to_vec(p).map_err(|e| e.to_string())?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
        let mut nonce = [0u8; 12];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce), plain.as_ref())
            .map_err(|_| "Encryption failed".to_string())?;
        let mut blob = Vec::with_capacity(16 + ct.len());
        blob.extend_from_slice(MAGIC);
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&ct);
        write_private(&self.file(&p.id), &blob)
    }

    pub fn load(&self, id: &str) -> Result<Profile, String> {
        let blob = std::fs::read(self.file(id)).map_err(|e| e.to_string())?;
        if blob.len() < 16 || &blob[..4] != MAGIC {
            return Err("Not a Phosphor Read profile file.".into());
        }
        let key = self
            .keys
            .get(id)?
            .ok_or("This profile's key is gone from the keyring, so it can't be read.")?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
        let plain = cipher
            .decrypt(Nonce::from_slice(&blob[4..16]), &blob[16..])
            .map_err(|_| "This profile couldn't be decrypted (wrong key or damaged file).")?;
        serde_json::from_slice(&plain).map_err(|e| e.to_string())
    }

    pub fn ids(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.strip_suffix(".prp").map(str::to_owned)
            })
            .collect();
        v.sort();
        v
    }

    /// All readable profiles, plus a note for any that couldn't be read.
    pub fn load_all(&self) -> (Vec<Profile>, Vec<String>) {
        let mut ok = Vec::new();
        let mut bad = Vec::new();
        for id in self.ids() {
            match self.load(&id) {
                Ok(p) => ok.push(p),
                Err(e) => bad.push(format!("{id}: {e}")),
            }
        }
        ok.sort_by_key(|a| a.name.to_lowercase());
        (ok, bad)
    }

    /// Permanent: removes the key first (so a half-finished delete still leaves
    /// the data unreadable), then overwrites and removes the file.
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        self.keys.remove(id)?;
        let f = self.file(id);
        if let Ok(meta) = std::fs::metadata(&f) {
            // Best effort only: on SSDs and CoW filesystems this may not reach
            // the old blocks. The key removal above is what makes it permanent.
            if let Ok(mut h) = std::fs::OpenOptions::new().write(true).open(&f) {
                let _ = h.write_all(&vec![0u8; meta.len() as usize]);
                let _ = h.sync_all();
            }
            std::fs::remove_file(&f).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn delete_all(&mut self) -> Result<usize, String> {
        let ids = self.ids();
        for id in &ids {
            self.delete(id)?;
        }
        let _ = std::fs::remove_dir(&self.dir);
        Ok(ids.len())
    }
}

fn write_private(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// One box for "City, state, and ZIP code" (as on a W-9): built from three
/// saved values, never saved itself.
pub const CITY_LINE: &str = "City, state and ZIP";

/// Words that mean a box is about somebody or something else. Filling your own
/// name in as your landlord's is worse than leaving the box empty.
const NOT_YOU: &[&str] = &[
    "spouse",
    "landlord",
    "lessor",
    "owner",
    "employer",
    "company",
    "business",
    "firm",
    "organization",
    "agency",
    "bank",
    "school",
    "witness",
    "notary",
    "reference",
    "emergency",
    "contact",
    "dependent",
    "dependents",
    "child",
    "children",
    "parent",
    "guardian",
    "mother",
    "father",
    "maiden",
    "beneficiary",
    "preparer",
    "agent",
    "representative",
    "requester",
    "physician",
    "doctor",
    "user",
    "username",
    "file",
    "account",
    "product",
    "vehicle",
    "pet",
];

/// "PhoneNumber", "Tenant_ZipCode2" and "Full name" all split into plain words.
fn words(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut prev_lower = false;
    for c in s.chars() {
        if !c.is_alphabetic() || (c.is_uppercase() && prev_lower) {
            out.push(String::new());
        }
        prev_lower = c.is_lowercase();
        if c.is_alphabetic() {
            out.last_mut().unwrap().extend(c.to_lowercase());
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

/// Guess which profile key a form field wants, from its name and label.
/// Facts from code: this is a fixed word list, not a model.
pub fn guess_key(name: &str, label: &str) -> Option<&'static str> {
    let mut w = words(name);
    w.extend(words(label));
    let has = |x: &[&str]| x.iter().any(|x| w.iter().any(|w| w == x));
    if has(NOT_YOU) {
        return None;
    }
    let joined = w.concat();
    let runs = |x: &[&str]| x.iter().any(|x| joined.contains(x));
    let zip = has(&["zip", "postcode", "zipcode"]) || runs(&["postalcode"]);
    let city = has(&["city", "town"]);
    if has(&["email"]) || runs(&["emailaddress"]) || (has(&["e"]) && has(&["mail"])) {
        return Some("Email");
    }
    if has(&["phone", "tel", "telephone", "mobile", "cell", "cellphone"]) {
        return Some("Phone");
    }
    if city && zip {
        return Some(CITY_LINE);
    }
    if zip {
        return Some("ZIP code");
    }
    if city {
        return Some("City");
    }
    // "State your reason" isn't an address.
    if has(&["province"]) || (has(&["state"]) && !has(&["your", "reason", "why", "the"])) {
        return Some("State");
    }
    if has(&["address", "street", "addr"]) {
        return Some("Street address");
    }
    let name = has(&["name"]);
    if runs(&["firstname", "givenname"]) || (name && has(&["first"]) && !has(&["last"])) {
        return Some("First name");
    }
    if runs(&["surname", "familyname"])
        || (name && has(&["last"]) && !has(&["first"]))
        || (runs(&["lastname"]) && !has(&["first"]))
    {
        return Some("Last name");
    }
    if name || runs(&["fullname"]) {
        return Some("Full name");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("pr-prof-{tag}-{}", std::process::id()))
    }

    #[test]
    fn roundtrip_and_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmpdir("rt");
        let _ = std::fs::remove_dir_all(&d);
        let mut s = Store::new(d.clone(), MemoryKeys::default());
        let mut p = Profile::new("Home");
        p.set("Full name", "Dennis Example");
        s.save(&p).unwrap();
        let back = s.load(&p.id).unwrap();
        assert_eq!(back, p);
        let f = d.join(format!("{}.prp", p.id));
        assert_eq!(
            std::fs::metadata(&f).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&d).unwrap().permissions().mode() & 0o777,
            0o700
        );
        // the plaintext must not be on disk
        let raw = std::fs::read(&f).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"Example"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn delete_destroys_key_and_file() {
        let d = tmpdir("del");
        let _ = std::fs::remove_dir_all(&d);
        let mut s = Store::new(d.clone(), MemoryKeys::default());
        let p = Profile::new("Work");
        s.save(&p).unwrap();
        // keep a copy of the ciphertext, as an SSD might
        let leftover = std::fs::read(d.join(format!("{}.prp", p.id))).unwrap();
        s.delete(&p.id).unwrap();
        assert!(s.ids().is_empty());
        assert!(s.keys.get(&p.id).unwrap().is_none());
        // the leftover copy is unreadable without the key
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{}.prp", p.id)), leftover).unwrap();
        assert!(s.load(&p.id).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn crafted_ids_stay_in_folder() {
        let s = Store::new(PathBuf::from("/p"), MemoryKeys::default());
        assert_eq!(s.file("../../etc/passwd"), PathBuf::from("/p/ecad.prp"));
    }

    #[test]
    fn guesses() {
        assert_eq!(guess_key("FullName", "Full name"), Some("Full name"));
        assert_eq!(
            guess_key("f1_02", "Your first name and middle initial"),
            Some("First name")
        );
        assert_eq!(guess_key("zip", ""), Some("ZIP code"));
        assert_eq!(guess_key("Tenant_Email", ""), Some("Email"));
        assert_eq!(guess_key("Agree", "I agree"), None);
        assert_eq!(guess_key("PhoneNumber", ""), Some("Phone"));
        assert_eq!(guess_key("Tenant_ZipCode2", ""), Some("ZIP code"));
        assert_eq!(
            guess_key("f1_8", "6 City, state, and ZIP code"),
            Some(CITY_LINE)
        );
        assert_eq!(guess_key("x", "First and last name"), Some("Full name"));
        // other people's details
        assert_eq!(guess_key("LandlordName", ""), None);
        assert_eq!(guess_key("x", "Spouse's first name"), None);
        assert_eq!(
            guess_key("x", "Business name, if different from above"),
            None
        );
        assert_eq!(guess_key("x", "Emergency contact phone"), None);
        assert_eq!(guess_key("x", "State your reason"), None);
    }

    #[test]
    fn city_line_is_built_not_saved() {
        let mut p = Profile::new("Home");
        assert!(p.get(CITY_LINE).is_none());
        p.set("City", "Oxford");
        p.set("State", "NC");
        p.set("ZIP code", "27565");
        assert_eq!(p.get(CITY_LINE).as_deref(), Some("Oxford, NC 27565"));
        assert!(p.usable_keys().contains(&CITY_LINE.to_string()));
    }
}
