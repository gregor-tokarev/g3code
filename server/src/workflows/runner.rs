use super::*;
use anyhow::anyhow;
use futures_util::StreamExt;
use std::process::Stdio;
use tokio::{io::AsyncWriteExt, process::Command};
use tokio_util::codec::{FramedRead, LinesCodec};

const NODE_HELP: &str = "Workflows need Node.js 24 or later. Install Node on the server or set G3_NODE to its full path, then reopen G3 Code.";
const HOST: &str = include_str!("host.mjs");
const RUNTIME: &str = include_str!("../../../assets/workflows/runtime.mjs");

fn node() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("G3_NODE").map(PathBuf::from) {
        ensure!(path.is_absolute() && path.is_file(), "{NODE_HELP}");
        return Ok(path);
    }
    which::which("node")
        .ok()
        .filter(|p| p.is_absolute())
        .or_else(|| {
            dirs::home_dir()
                .map(|p| p.join(".local/share/vite-plus/bin/node"))
                .filter(|p| p.is_file())
        })
        .or_else(|| {
            [
                "/opt/homebrew/bin/node",
                "/usr/local/bin/node",
                "/usr/bin/node",
            ]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
        })
        .context(NODE_HELP)
}

struct Worker {
    inner: Shared,
    token: Id,
    file: String,
    run: Option<Id>,
}

impl Worker {
    fn active(&self, state: &State) -> bool {
        match self.run {
            None => state.checking.get(&self.file) == Some(&self.token),
            Some(id) => state.workers.get(&id) == Some(&self.token),
        }
    }
    fn live(&self) -> bool {
        self.inner
            .upgrade()
            .is_some_and(|server| self.active(&server.lock().unwrap().workflows))
    }
    async fn communicate(
        &self,
        path: &Path,
        source: &str,
        run: Option<WorkflowRun>,
    ) -> Result<Option<Vec<Definition>>> {
        if !self.live() {
            return Ok(None);
        }
        let mut command = Command::new(node()?);
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .args(["--no-warnings", "--input-type=module", "--eval", HOST])
            .current_dir(path.parent().context("No workflows folder")?)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context(NODE_HELP)?;
        let mut input = child.stdin.take().context("Cannot send workflow")?;
        let mut output = FramedRead::new(
            child
                .stdout
                .take()
                .context("Cannot receive workflow output")?,
            LinesCodec::new_with_max_length(4 << 20),
        );
        let mut header =
            serde_json::to_vec(&json!({"source":source,"path":path,"run":run,"runtime":RUNTIME}))?;
        header.push(b'\n');
        input.write_all(&header).await.context(NODE_HELP)?;
        let started = std::time::Instant::now();
        let mut timer = tokio::time::interval(Duration::from_millis(200));
        loop {
            let next = tokio::select! {
                item=output.next()=>item,
                _=timer.tick()=>{
                    let timeout=self.run.is_none() && started.elapsed()>Duration::from_secs(15);
                    if timeout || !self.live(){
                        #[cfg(unix)]
                        if let Some(pid)=child.id(){
                            use nix::{sys::signal::{killpg,Signal},unistd::Pid};
                            let _=killpg(Pid::from_raw(pid as i32),Signal::SIGKILL);
                        }
                        let _=child.kill().await;
                        ensure!(!timeout,"Workflow took more than 15 seconds to load.");
                        return Ok(None);
                    }
                    continue;
                }
            };
            let line = next.context(NODE_HELP)??;
            let Some(body) = line.strip_prefix("G3:") else {
                continue;
            };
            let msg: Value = serde_json::from_str(body)?;
            let op = msg["op"].as_str().context("Missing workflow operation")?;
            if op == "error" {
                bail!("{}", msg["message"].as_str().unwrap_or("Workflow failed."));
            }
            if op == "loaded" && self.run.is_none() {
                return Ok(Some(serde_json::from_value(msg["definitions"].clone())?));
            }
            let Some(id) = self.run else {
                bail!("Workflow steps only run inside a workflow.")
            };
            let result = {
                let Some(server) = self.inner.upgrade() else {
                    return Ok(None);
                };
                let mut engine = server.lock().unwrap();
                if !self.active(&engine.workflows) {
                    return Ok(None);
                }
                let result = engine.workflow_call(id, op, &msg)?;
                engine.emit(Event::WorkflowChanged);
                result
            };
            let Some(value) = result else {
                return Ok(None);
            };
            let mut bytes = serde_json::to_vec(&json!({"value":value}))?;
            bytes.push(b'\n');
            input.write_all(&bytes).await?;
        }
    }
}

pub(super) fn launch(
    inner: Shared,
    token: Id,
    path: PathBuf,
    source: String,
    run: Option<WorkflowRun>,
) {
    let file = path.file_name().unwrap().to_string_lossy().to_string();
    let id = run.as_ref().map(|r| r.id);
    let worker = Worker {
        inner,
        token,
        file: file.clone(),
        run: id,
    };
    tokio::spawn(async move {
        let result = worker.communicate(&path, &source, run).await;
        let Some(server) = worker.inner.upgrade() else {
            return;
        };
        let mut engine = server.lock().unwrap();
        let state = &mut engine.workflows;
        if !worker.active(state) {
            return;
        }
        if let Some(id) = id {
            state.workers.remove(&id);
            if let Err(error) = result
                && let Err(e) = state.pause(id, format!("{error:#}"))
            {
                state.problem = Some(e.to_string());
            }
        } else {
            state.checking.remove(&file);
            let result = result.and_then(|definitions| {
                let definitions = definitions.ok_or_else(|| anyhow!("File did not load."))?;
                for d in &definitions {
                    if let Some((other, _)) = state.lookup(&d.name, Some(d.version)) {
                        ensure!(
                            other.details.file == file,
                            "{} v{} already exists in {}",
                            d.name,
                            d.version,
                            other.details.file
                        );
                    }
                }
                Ok(definitions)
            });
            if let Some(f) = state.files.get_mut(&file) {
                f.ready = true;
                match result {
                    Ok(definitions) => {
                        f.details.error = None;
                        f.details.names = definitions.iter().map(|d| d.name.clone()).collect();
                        f.definitions = definitions;
                        f.loaded = source;
                    }
                    Err(e) => f.details.error = Some(format!("{e:#}")),
                }
            }
        }
        engine.emit(Event::WorkflowChanged);
    });
}
