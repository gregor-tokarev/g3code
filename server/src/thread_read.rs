//! Read only the text of a referenced conversation, on demand. Keep agent
//! tools on the same bounded read path as the desktop's linked reader.
use super::*;
use crate::transport::pairing::peers::Action;

const PAGE_BYTES: usize = 160 * 1024;
const MESSAGE_CHARS: usize = 20_000;

impl ThreadRead {
    pub(crate) fn reference(&self) -> ThreadReference {
        ThreadReference {
            thread: self.thread_id,
            environment: self.environment_id,
        }
    }

    fn count(&self) -> Result<usize> {
        let count = usize::from(self.limit.unwrap_or(20));
        ensure!(
            (1..=50).contains(&count),
            "Choose between 1 and 50 messages."
        );
        ensure!(
            self.before_position.is_none_or(|n| n > 0),
            "Invalid message cursor."
        );
        Ok(count)
    }
}

pub(crate) async fn read(owner: Arc<Mutex<Engine>>, query: ThreadRead) -> Result<ThreadPage> {
    let Some(env) = query.environment_id else {
        return local(owner, query, false).await;
    };
    let count = query.count()?;
    let thread = query.thread_id;
    let before = query.before_position.unwrap_or(i64::MAX);
    let peer = owner.lock().unwrap().delegation_target(env)?;
    let page: ThreadPage = peer.delegate(Action::ReadThread(query)).await?;
    ensure!(
        peer.still_linked(&owner.lock().unwrap(), env),
        "The machine link changed."
    );
    ensure!(
        page.environment_id == env
            && page.thread_id == thread
            && page.items.len() <= count
            && page.items.iter().all(|item| matches!(
                item.role,
                Role::User | Role::Assistant | Role::Plan
            ) && (1..before).contains(&item.position)
                && item.text.chars().take(MESSAGE_CHARS + 1).count() <= MESSAGE_CHARS)
            && page
                .items
                .windows(2)
                .all(|pair| pair[0].position < pair[1].position)
            && page
                .before_position
                .is_none_or(|pos| page.items.first().is_some_and(|i| i.position == pos))
            && page.items.iter().map(|item| item.text.len()).sum::<usize>() <= PAGE_BYTES,
        "Invalid thread page from the linked machine."
    );
    Ok(page)
}

pub(crate) async fn local(
    owner: Arc<Mutex<Engine>>,
    query: ThreadRead,
    linked: bool,
) -> Result<ThreadPage> {
    tokio::task::spawn_blocking(move || {
        let engine = owner.lock().unwrap();
        let environment_id = engine.state.environment_id;
        if linked {
            engine.require_links()?;
            ensure!(
                query.environment_id == Some(environment_id),
                "The thread belongs to a different machine."
            );
        }
        let t = engine.thread(query.thread_id)?;
        ensure!(
            !t.unsent && !t.side_chat && t.section != Section::Archived,
            "This conversation is unavailable."
        );
        let (items, before_position) = engine.db.reference_items(
            t.id,
            query.before_position,
            query.count()?,
            MESSAGE_CHARS,
            PAGE_BYTES,
        )?;
        Ok(ThreadPage {
            environment_id,
            thread_id: t.id,
            title: t.title.clone(),
            working: t.running,
            items,
            before_position,
        })
    })
    .await?
}
