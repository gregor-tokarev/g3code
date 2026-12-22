//! Local receipts for opt-in server links. The vault holds only the key
//! issued by the destination after pairing and the original TLS pin. Never
//! replace an existing link until the new one can be recovered.
use super::*;
use crate::transport::credentials::{Receipt, Vault};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct SavedLink {
    link: EnvironmentLink,
    receipt: Receipt,
}

impl SavedLink {
    fn vault(&self, root: &Path) -> Vault {
        self.receipt.link(root, &self.link.address)
    }

    async fn open(&self, root: &Path) -> Result<Target> {
        ensure!(
            self.receipt.environment == self.link.id,
            "Pair with this environment again."
        );
        let token = self.vault(root).read().await?;
        let target = Target::open(&self.link.address, &token)?;
        ensure!(
            target.url.origin().ascii_serialization() == self.link.address
                && target.key.len() == 32
                && target.key.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid saved connection. Pair again."
        );
        Ok(target)
    }
}

impl Outgoing {
    pub(crate) fn load(db: &crate::store::Store, state: &mut crate::Snapshot) -> Result<Self> {
        let saved = db.saved_links()?;
        for entry in &saved {
            let mut link = entry.link.clone();
            link.status = "Not connected".into();
            state.links.push(link);
        }
        Ok(Self {
            saved,
            ..Default::default()
        })
    }
}

impl Engine {
    fn change_saved_link(
        &mut self,
        id: Id,
        replace: Option<SavedLink>,
    ) -> Result<Option<SavedLink>> {
        let old = self.peers.saved.iter().find(|s| s.link.id == id).cloned();
        if old.is_some() || replace.is_some() {
            let mut saved = self.peers.saved.clone();
            saved.retain(|s| s.link.id != id);
            saved.extend(replace);
            self.db.save_links(&saved)?;
            self.peers.saved = saved;
        }
        Ok(old)
    }
}

impl Server {
    /// Best effort on graceful exit. The remote server still enforces expiry
    /// and manual revocation after a crash or a network failure.
    pub async fn release_temporary_links(&self) {
        let temporary = {
            let e = self.inner.lock().unwrap();
            e.peers
                .targets
                .iter()
                .filter(|(id, _)| !e.peers.saved.iter().any(|s| s.link.id == **id))
                .map(|(_, target)| target.clone())
                .collect::<Vec<_>>()
        };
        let mut tasks = tokio::task::JoinSet::new();
        for target in temporary {
            tasks.spawn(async move {
                let _ = target.send(Action::Forget).await;
            });
        }
        let _ = tokio::time::timeout(Duration::from_millis(750), async {
            while tasks.join_next().await.is_some() {}
        })
        .await;
    }

    pub(crate) fn reconnect_links(&self) {
        let needed = {
            let e = self.inner.lock().unwrap();
            !e.peers.saved.is_empty() && identity(&e).2
        };
        if needed {
            let server = self.clone();
            tokio::spawn(async move {
                server.restore_links().await;
            });
        }
    }

    pub(super) async fn restore_links(&self) {
        let gate = self.inner.lock().unwrap().peers.restoring.clone();
        let _guard = gate.lock().await;
        let (root, saved) = {
            let e = self.inner.lock().unwrap();
            if !identity(&e).2 {
                return;
            }
            (e.root.clone(), e.peers.saved.clone())
        };
        for saved in saved {
            let id = saved.link.id;
            let current = |e: &Engine| {
                identity(e).2
                    && !e.peers.targets.contains_key(&id)
                    && e.peers.saved.iter().any(|s| s.receipt == saved.receipt)
            };
            if !current(&self.inner.lock().unwrap()) {
                continue;
            }
            let result = saved.open(&root).await;
            let mut e = self.inner.lock().unwrap();
            if !current(&e) {
                continue;
            }
            let status = match result {
                Ok(target) => {
                    e.peers.targets.insert(id, target);
                    "Not checked".to_owned()
                }
                Err(err) => err.to_string(),
            };
            if let Some(link) = e.state.links.iter_mut().find(|l| l.id == id)
                && link.status != status
            {
                link.status = status;
                e.emit(Event::Snapshot(e.state.clone()));
            }
        }
    }

    pub(super) async fn install_link(
        &self,
        link: EnvironmentLink,
        target: Target,
        pin: Option<&str>,
        remember: bool,
    ) -> Result<()> {
        let id = link.id;
        let root = self.inner.lock().unwrap().root.clone();
        let new = remember.then(|| SavedLink {
            link: link.clone(),
            receipt: Receipt::new(id),
        });
        if let Some(saved) = &new {
            let token = pin.map_or_else(
                || target.key.clone(),
                |cert| format!("lan1.{cert}.{}", target.key),
            );
            if let Err(err) = saved.vault(&root).store(token).await {
                let _ = target.send(Action::Forget).await;
                return Err(err);
            }
        }
        let change = (|| -> Result<_> {
            let mut e = self.inner.lock().unwrap();
            e.require_links()?;
            let old = e.change_saved_link(id, new.clone())?;
            let old_target = e.peers.targets.insert(id, target.clone());
            e.state.links.retain(|l| l.id != id);
            e.state.links.push(link);
            e.emit(Event::Snapshot(e.state.clone()));
            Ok((old, old_target))
        })();
        match change {
            Ok((old, previous)) => {
                // A new link may replace a saved one before startup has
                // restored it. A vault error must not skip remote revocation.
                let previous = match (&old, previous) {
                    (Some(saved), None) => saved.open(&root).await.ok(),
                    (_, previous) => previous,
                };
                if let Some(previous) = previous {
                    let _ = previous.send(Action::Forget).await;
                }
                if let Some(old) = old {
                    old.vault(&root).delete().await.context(
                        "Connected. Could not remove the previous link from the credential store.",
                    )?;
                }
                Ok(())
            }
            Err(err) => {
                if let Some(new) = new {
                    let _ = new.vault(&root).delete().await;
                }
                let _ = target.send(Action::Forget).await;
                Err(err)
            }
        }
    }

    pub(super) async fn forget_link(&self, id: Id) -> Result<()> {
        let (root, saved, target) = {
            let mut e = self.inner.lock().unwrap();
            let saved = e.change_saved_link(id, None)?;
            let target = e.peers.targets.remove(&id);
            ensure!(
                target.is_some() || saved.is_some(),
                "This link was already removed."
            );
            e.state.links.retain(|l| l.id != id);
            e.emit(Event::Snapshot(e.state.clone()));
            (e.root.clone(), saved, target)
        };
        let mut target = target;
        let mut removed = Ok(());
        if let Some(saved) = saved {
            if target.is_none() {
                target = saved.open(&root).await.ok();
            }
            removed = saved.vault(&root).delete().await;
        }
        if let Some(target) = target
            && target.send(Action::Forget).await.is_ok()
        {
            return removed;
        }
        removed?;
        anyhow::bail!(
            "The other machine did not answer. Revoke the session in Sharing & access on that machine."
        )
    }
}
