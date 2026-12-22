//! Connect and validate a desktop route before installing it in the window.
//! The invitation lives only through the handshake. A remembered session
//! uses an independent grant and, for a private network, the same TLS pin.
use super::*;
use anyhow::ensure;
use g3_server::transport::credentials::Receipt;
use tokio::sync::oneshot;

pub(super) struct Remote {
    pub endpoint: Endpoint,
    pub profile: Option<PathBuf>,
    pub token: String,
    pub remember: Option<oneshot::Sender<PendingGrant>>,
}
impl Remote {
    pub(super) fn new(endpoint: Endpoint, token: String) -> Self {
        Self {
            endpoint,
            token,
            remember: None,
            profile: None,
        }
    }
}

pub struct OpenedEnvironment {
    pub client: Client,
    pub environment: g3_server::Id,
    pub name: String,
    pub grant: Option<(Receipt, PendingGrant)>,
}

/// If Add is cancelled during the handshake, a newer connection wins the
/// race, or the first snapshot fails, retire the unused reconnect grant.
pub struct PendingGrant {
    address: String,
    key: Option<String>,
}
impl PendingGrant {
    pub(super) fn new(address: String, key: String) -> Self {
        Self {
            address,
            key: Some(key),
        }
    }
    pub fn accept(mut self) -> String {
        self.key.take().expect("pending desktop grant")
    }
}
impl Drop for PendingGrant {
    fn drop(&mut self) {
        if let Some(key) = self.key.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let address = std::mem::take(&mut self.address);
            runtime.spawn(async move {
                let _ = g3_server::transport::pairing::release_desktop(&address, &key).await;
            });
        }
    }
}

fn valid_session(key: &str) -> bool {
    key.strip_prefix("desktop1.")
        .is_some_and(|v| v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(super) fn grant_key(original: &str, grant: &str) -> Option<String> {
    if !valid_session(grant) || original == grant {
        return None;
    }
    if let Some(sealed) = original.strip_prefix("lan1.") {
        let (cert, key) = sealed.split_once('.')?;
        if key == grant {
            return None;
        }
        return Some(format!("lan1.{cert}.{grant}"));
    }
    Some(grant.into())
}

impl Client {
    pub async fn open_environment(
        base: PathBuf,
        endpoint: Endpoint,
        token: String,
    ) -> Result<OpenedEnvironment> {
        let mut remote = Remote::new(endpoint, token);
        let grant = matches!(remote.endpoint, Endpoint::Direct(_)).then(|| {
            let (tx, grant) = oneshot::channel();
            remote.remember = Some(tx);
            grant
        });
        let (client, state) = Self::verify_environment(base, remote).await?;
        let name = state
            .options
            .preferences
            .get("environment.name")
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or(state.machine);
        // A standalone server token must never be remembered. Only an
        // explicitly scoped pairing can produce a resumable connection.
        let grant = if let Some(grant) = grant
            && state.client_scopes.is_some()
        {
            grant
                .await
                .ok()
                .map(|key| (Receipt::new(state.environment_id), key))
        } else {
            None
        };
        Ok(OpenedEnvironment {
            client,
            name,
            environment: state.environment_id,
            grant,
        })
    }

    pub async fn restore_environment(
        base: PathBuf,
        endpoint: Endpoint,
        receipt: Option<Receipt>,
        session: Option<String>,
    ) -> Result<Self> {
        let token = match (&endpoint, receipt, session) {
            (Endpoint::Ssh { .. }, None, None) => String::new(),
            (Endpoint::Direct(address), Some(saved), session) => {
                ensure!(
                    Endpoint::direct(address)? == endpoint,
                    "Invalid saved address. Pair again."
                );
                let token = match session {
                    Some(token) => token,
                    None => saved.desktop(&base, address).read().await?,
                };
                let key = token
                    .strip_prefix("lan1.")
                    .and_then(|s| s.split_once('.'))
                    .map_or(token.as_str(), |(_, k)| k);
                ensure!(valid_session(key), "Invalid desktop session. Pair again.");
                token
            }
            _ => bail!("Pair with this machine again."),
        };
        let (client, state) = Self::verify_environment(base, Remote::new(endpoint, token)).await?;
        if let Some(saved) = receipt {
            ensure!(
                state.environment_id == saved.environment && state.client_scopes.is_some(),
                "This is a different environment. Pair again."
            );
        }
        Ok(client)
    }

    async fn verify_environment(
        base: PathBuf,
        mut remote: Remote,
    ) -> Result<(Self, g3_server::Snapshot)> {
        remote.profile = Some(base.clone());
        let mut client = Self::initialize(base, Some(remote), false)?;
        let Event::Snapshot(state) =
            tokio::time::timeout(Duration::from_secs(90), client.call(Request::Snapshot))
                .await
                .context("The environment did not respond in time.")??
        else {
            bail!("The host did not return a G3 workspace.");
        };
        Ok((client, state))
    }
}
