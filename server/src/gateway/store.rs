//! Private file pair. The key is created once, never regenerated for an existing
//! store, and neither file is exposed in the settings protocol.
use super::*;
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs,
    io::{Read, Write},
};
const CONTEXT: &[u8] = b"g3code-mcp-v1";
const MAX: u64 = 4 * 1024 * 1024;

fn key(root: &Path, create: bool) -> Result<LessSafeKey> {
    let path = root.join("mcp.key");
    let mut bytes = [0; 32];
    if create && !path.try_exists()? {
        SystemRandom::new()
            .fill(&mut bytes)
            .ok()
            .context("Key generation failed")?;
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(&path)?;
    } else {
        let meta = path.symlink_metadata()?;
        ensure!(meta.is_file() && meta.len() == 32, "Missing private key");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(
                meta.mode() & 0o077 == 0 && meta.uid() == nix::unistd::Uid::effective().as_raw(),
                "Insecure key permissions"
            );
        }
        fs::File::open(&path)?.read_exact(&mut bytes)?;
    }
    Ok(LessSafeKey::new(
        UnboundKey::new(&aead::AES_256_GCM, &bytes)
            .ok()
            .context("Invalid key")?,
    ))
}

pub(super) fn load(root: &Path) -> Result<Config> {
    let path = root.join("mcp.bin");
    if !path.try_exists()? {
        return Ok(Config::default());
    }
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_file() && meta.len() <= MAX, "Invalid data");
    let mut bytes = fs::read(path)?;
    let (nonce, ct) = bytes
        .split_at_mut_checked(aead::NONCE_LEN)
        .context("Invalid header")?;
    let nonce = Nonce::try_assume_unique_for_key(nonce)
        .ok()
        .context("Invalid nonce")?;
    let plain = key(root, false)?
        .open_in_place(nonce, Aad::from(CONTEXT), ct)
        .ok()
        .context("Cannot open MCP registry")?;
    Ok(serde_json::from_slice(plain)?)
}
pub(super) fn save(root: &Path, config: &Config) -> Result<()> {
    let mut bytes = serde_json::to_vec(config)?;
    let mut nonce = [0; aead::NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce)
        .ok()
        .context("Nonce generation failed")?;
    key(root, !root.join("mcp.bin").try_exists()?)?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(CONTEXT),
            &mut bytes,
        )
        .ok()
        .context("Cannot seal MCP registry")?;
    ensure!(bytes.len() + nonce.len() <= MAX as usize, "Too large.");
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.write_all(&nonce)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(root.join("mcp.bin"))?;
    Ok(())
}
