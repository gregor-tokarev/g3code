//! Local counts only. Never put paths, prompts, tool output or credentials in this cache.
use super::*;

pub(super) fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "BEGIN;
         CREATE TABLE usage_permissions (
            provider TEXT PRIMARY KEY, location TEXT NOT NULL, revision TEXT NOT NULL
         );
         CREATE TABLE usage_files (
            provider TEXT NOT NULL REFERENCES usage_permissions(provider) ON DELETE CASCADE,
            file TEXT NOT NULL, modified INTEGER NOT NULL, size INTEGER NOT NULL,
            latest INTEGER NOT NULL, bytes INTEGER NOT NULL, incomplete INTEGER NOT NULL, samples TEXT NOT NULL,
            PRIMARY KEY (provider, file)
         ) WITHOUT ROWID;
         CREATE INDEX recent_usage_files ON usage_files(provider,latest DESC,file,bytes,incomplete);
         PRAGMA user_version=3;
         COMMIT;",
    )?;
    Ok(())
}

impl Store {
    pub(crate) fn usage_location(&self, provider: &str) -> Result<Id> {
        let id: String = self.0.query_row(
            "SELECT location FROM usage_permissions WHERE provider=?1",
            [provider],
            |r| r.get(0),
        )?;
        Ok(id.parse()?)
    }

    pub(crate) fn usage_permissions(&self, providers: &[Provider]) -> Result<BTreeMap<String, Id>> {
        use crate::import::history::location;
        let mut active = BTreeMap::new();
        let mut query = self
            .0
            .prepare("SELECT provider, location, revision FROM usage_permissions")?;
        let permissions = query
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (provider, root, revision) in permissions {
            // A changed CODEX_HOME etc. may contain another user's sessions.
            if location(self, providers, &provider).is_ok_and(|(_, key)| key.to_string() == root) {
                active.insert(provider, revision.parse()?);
            } else {
                self.set_usage_permission(&provider, None)?;
            }
        }
        if !active.is_empty() {
            self.expire_usage()?;
        }
        Ok(active)
    }

    pub(crate) fn set_usage_permission(&self, name: &str, grant: Option<(Id, Id)>) -> Result<()> {
        if let Some((location, revision)) = grant {
            self.0.execute(
                "INSERT INTO usage_permissions VALUES (?1,?2,?3)",
                params![name, location.to_string(), revision.to_string()],
            )?;
        } else {
            // ON DELETE CASCADE also drops all counters for this provider.
            self.0
                .execute("DELETE FROM usage_permissions WHERE provider=?1", [name])?;
        }
        Ok(())
    }

    pub(crate) fn expire_usage(&self) -> Result<()> {
        // Re-read unchanged logs once after a decoder change. Preserve the
        // most recent counts if a session has already been archived.
        const DECODER: u32 = 1;
        let previous: Option<String> = self
            .0
            .query_row(
                "SELECT data FROM settings WHERE id='usage-decoder'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if previous.as_deref() != Some(DECODER.to_string().as_str()) {
            let tx = self.0.unchecked_transaction()?;
            tx.execute("UPDATE usage_files SET modified=-1", [])?;
            self.put("settings", "usage-decoder", &DECODER)?;
            tx.commit()?;
        }
        self.0.execute(
            "DELETE FROM usage_files WHERE latest < ?1",
            [now() - crate::import::history::KEEP_SECONDS],
        )?;
        Ok(())
    }

    pub(crate) fn usage_index(&self, provider: &str) -> Result<HashMap<Id, (i64, u64)>> {
        let mut query = self.0.prepare(
            "SELECT file,modified,size FROM usage_files WHERE provider=?1 ORDER BY latest DESC LIMIT 8192")?;
        let mut index = HashMap::new();
        let mut rows = query.query([provider])?;
        while let Some(r) = rows.next()? {
            index.insert(
                r.get::<_, String>(0)?.parse()?,
                (r.get(1)?, u64::try_from(r.get::<_, i64>(2)?)?),
            );
        }
        Ok(index)
    }

    pub(crate) fn save_usage_file(
        &self,
        provider: &str,
        file: Id,
        stamp: (i64, u64),
        latest: i64,
        samples: &str,
        incomplete: bool,
    ) -> Result<()> {
        self.0
            .prepare_cached(
                "INSERT INTO usage_files VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(provider,file) DO UPDATE SET modified=excluded.modified,
               size=excluded.size, latest=excluded.latest, bytes=excluded.bytes,
               incomplete=excluded.incomplete, samples=excluded.samples",
            )?
            .execute(params![
                provider,
                file.to_string(),
                stamp.0,
                i64::try_from(stamp.1)?,
                latest,
                i64::try_from(samples.len())?,
                incomplete,
                samples
            ])?;
        Ok(())
    }

    /// Bound retention even if old logs are continually moved or removed.
    /// The covering index avoids loading sample JSON to enforce this budget.
    pub(crate) fn trim_usage(&self, provider: &str) -> Result<(usize, bool)> {
        let mut bytes = 0i64;
        let mut incomplete = 0;
        let mut trim_at = None;
        {
            let mut query = self.0.prepare_cached(
                "SELECT bytes,incomplete,latest,file FROM usage_files WHERE provider=?1 ORDER BY latest DESC,file")?;
            let mut rows = query.query([provider])?;
            let mut count = 0;
            while let Some(r) = rows.next()? {
                bytes += r.get::<_, i64>(0)?;
                count += 1;
                if bytes > 32 << 20 || count > 8192 {
                    trim_at = Some((r.get::<_, i64>(2)?, r.get::<_, String>(3)?));
                    break;
                }
                incomplete += usize::from(r.get::<_, bool>(1)?);
            }
        }
        if let Some((latest, file)) = trim_at {
            self.0.execute("DELETE FROM usage_files WHERE provider=?1 AND (latest<?2 OR (latest=?2 AND file>=?3))", params![provider,latest,file])?;
            Ok((incomplete, true))
        } else {
            Ok((incomplete, false))
        }
    }

    /// Copy a bounded page under the engine lock. Decode it after releasing the lock.
    pub(crate) fn usage_rows(
        &self,
        provider: &str,
        page: Option<(i64, String)>,
    ) -> Result<Vec<(i64, String, String)>> {
        let (latest, file) = page.unwrap_or((i64::MAX, String::new()));
        let mut query = self.0.prepare_cached(
            "SELECT latest,file,samples FROM usage_files WHERE provider=?1 AND (latest<?2 OR (latest=?2 AND file>?3))
             AND samples <> '[]' ORDER BY latest DESC,file LIMIT 128")?;
        let mut rows = query.query(params![provider, latest, file])?;
        let mut out = Vec::new();
        let mut bytes = 0;
        while let Some(r) = rows.next()? {
            let samples: String = r.get(2)?;
            bytes += samples.len();
            out.push((r.get(0)?, r.get(1)?, samples));
            if bytes >= 1024 * 1024 {
                break;
            }
        }
        Ok(out)
    }
}
