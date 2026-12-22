//! A saved route holds a random lookup ID, never the invitation, server
//! token, or reconnect key. Bind each vault entry to the receiving profile,
//! the exact destination and its purpose before sending anything over a socket.
use crate::Id;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub struct Receipt {
    slot: Id,
    pub environment: Id,
}
impl Receipt {
    pub fn new(environment: Id) -> Self {
        Self {
            slot: Id::new_v4(),
            environment,
        }
    }
    pub fn desktop(&self, root: &Path, address: &str) -> Vault {
        self.vault(root, "desktop", address)
    }
    pub(super) fn link(&self, root: &Path, address: &str) -> Vault {
        self.vault(root, "link", address)
    }
    fn vault(&self, root: &Path, kind: &str, address: &str) -> Vault {
        let mut digest = Sha256::new();
        digest.update(root.as_os_str().as_encoded_bytes());
        digest.update([0]);
        digest.update(self.environment.as_bytes());
        digest.update(self.slot.as_bytes());
        digest.update(address.as_bytes());
        Vault(format!("{kind}-{:x}", digest.finalize()))
    }
}

pub struct Vault(String);
impl Vault {
    pub async fn store(&self, grant: String) -> Result<()> {
        ensure!(
            !grant.is_empty() && grant.len() <= 8192,
            "Invalid reconnect grant."
        );
        native::store(self.0.clone(), grant.into_bytes())
            .await
            .context("Could not save access in the system credential store.")
    }
    pub async fn read(&self) -> Result<String> {
        let bytes = native::read(self.0.clone()).await.context(
            "Unable to restore access. Unlock the system credential store or pair again.",
        )?;
        String::from_utf8(bytes)
            .map_err(|_| anyhow::anyhow!("Invalid saved connection. Pair again."))
    }
    pub async fn delete(&self) -> Result<()> {
        native::delete(self.0.clone())
            .await
            .context("Could not remove saved access. Revoke the session on the other machine.")
    }
}

#[cfg(target_os = "macos")]
mod native {
    use anyhow::Result;
    use security_framework::passwords::*;
    use tokio::task::spawn_blocking;
    const SERVICE: &str = "G3 Code paired environments";
    pub(super) async fn store(account: String, data: Vec<u8>) -> Result<()> {
        spawn_blocking(move || set_generic_password(SERVICE, &account, &data)).await??;
        Ok(())
    }
    pub(super) async fn read(account: String) -> Result<Vec<u8>> {
        Ok(spawn_blocking(move || get_generic_password(SERVICE, &account)).await??)
    }
    pub(super) async fn delete(account: String) -> Result<()> {
        if let Err(e) = spawn_blocking(move || delete_generic_password(SERVICE, &account)).await?
            && e.code() != -25300
        {
            // errSecItemNotFound
            return Err(e.into());
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod native {
    use anyhow::{Context, Result};
    const LABEL: &str = "G3 Code paired environments";
    async fn vault() -> Result<oo7::Keyring> {
        let ring = oo7::Keyring::new().await?;
        ring.unlock().await?;
        Ok(ring)
    }
    fn attributes(account: &str) -> Vec<(&str, &str)> {
        vec![("application", "g3code"), ("paired-environment", account)]
    }
    pub(super) async fn store(account: String, data: Vec<u8>) -> Result<()> {
        vault()
            .await?
            .create_item(LABEL, &attributes(&account), data.as_slice(), true)
            .await?;
        Ok(())
    }
    pub(super) async fn read(account: String) -> Result<Vec<u8>> {
        let ring = vault().await?;
        let item = ring
            .search_items(&attributes(&account))
            .await?
            .into_iter()
            .next()
            .context("No stored connection.")?;
        item.unlock().await?;
        Ok(item.secret().await?.to_vec())
    }
    pub(super) async fn delete(account: String) -> Result<()> {
        for item in vault().await?.search_items(&attributes(&account)).await? {
            item.delete().await?;
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod native {
    use anyhow::{Result, bail};
    pub(super) async fn store(_: String, _: Vec<u8>) -> Result<()> {
        bail!("No system credential store.")
    }
    pub(super) async fn read(_: String) -> Result<Vec<u8>> {
        bail!("No system credential store.")
    }
    pub(super) async fn delete(_: String) -> Result<()> {
        bail!("No system credential store.")
    }
}
