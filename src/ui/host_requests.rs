//! A request and its reply belong to one desktop connection. Serials can
//! collide across machines. A disconnected or timed-out operation must not
//! complete another window's edit.
use super::*;
use anyhow::Context as _;
use futures_util::future::{Either, select};
use tokio::sync::oneshot;

#[derive(Default)]
pub(super) struct Requests(HashMap<u64, oneshot::Sender<api::Event>>);

impl Requests {
    pub(super) fn receive(&mut self, serial: Option<u64>, event: &mut api::Event) -> bool {
        if matches!(event, api::Event::Disconnected(_)) {
            self.0.clear();
            return false;
        }
        let Some(reply) = serial.and_then(|id| self.0.remove(&id)) else {
            return false;
        };
        let _ = reply.send(std::mem::replace(event, api::Event::Ok));
        true
    }
}

impl Workspace {
    pub(super) async fn call_host(
        view: &WeakEntity<Self>,
        cx: &mut AsyncApp,
        prepare: impl FnOnce(&Self) -> anyhow::Result<Request>,
    ) -> anyhow::Result<api::Event> {
        let (serial, reply) = view.update(cx, |ws, _| -> anyhow::Result<_> {
            let request = prepare(ws)?;
            let (sender, reply) = oneshot::channel();
            let serial = ws.client.send(request)?;
            ws.host_requests.0.insert(serial, sender);
            Ok((serial, reply))
        })??;
        let deadline = cx
            .background_executor()
            .timer(std::time::Duration::from_secs(30));
        match select(reply, Box::pin(deadline)).await {
            Either::Left((response, _)) => match response.context("The machine disconnected.")? {
                api::Event::Error(error) => anyhow::bail!("{error}"),
                response => Ok(response),
            },
            Either::Right(_) => {
                let _ = view.update(cx, |ws, _| ws.host_requests.0.remove(&serial));
                anyhow::bail!("The machine did not respond in time.");
            }
        }
    }
}
