//! Account only for known Jacket work directories. Published destinations are
//! never traversed, and storage summaries never include access configuration.
use super::{check_directory, load, remove_dir, Removal};
use crate::{recovery, Desktop};
use std::{fs, io, path::Path, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetainedId {
    Download(String),
    Leftover(String),
    Legacy(String),
}

#[derive(Clone, Debug)]
pub struct RetainedJob {
    pub id: RetainedId,
    pub title: String,
    pub age: Duration,
    pub bytes: u64,
}

impl Desktop {
    /// A snapshot for display only. Recheck ownership and state on deletion.
    pub fn retained_jobs(&self) -> Result<Vec<RetainedJob>, String> {
        // Snapshot claims and recipes together. Release the queue before
        // traversing potentially large cache directories.
        let (active, downloads) = {
            let mut queue = self.download_queue()?;
            (queue.active.clone(), queue.reload(&self.downloads_root())?)
        };
        let mut jobs = Vec::new();
        let cache = self.download_cache_root();
        check_directory(&cache)?;
        for item in downloads {
            let id = &item.recipe.job_id;
            if item.waiting() || active.as_ref() == Some(id) {
                continue;
            }
            let dir = recovery::job_directory(&cache, id).map_err(|e| e.to_string())?;
            let saved = item.saved();
            if saved && !dir.try_exists().map_err(|e| e.to_string())? {
                continue;
            }
            let mut bytes = usage(&dir)?;
            if !saved {
                bytes = bytes.saturating_add(usage(&self.download_path(id)?)?);
            }
            jobs.push(RetainedJob {
                age: item.recipe.age(),
                id: if saved {
                    RetainedId::Leftover(id.clone())
                } else {
                    RetainedId::Download(id.clone())
                },
                title: item.recipe.plan.title,
                bytes,
            });
        }
        // Before the durable queue, recovery and media shared one job directory.
        // Include dismissed jobs too. Deletion takes the same exclusive lease
        // that protects legacy exports, even if a job started after this scan.
        let root = self.jobs_root();
        check_directory(&root)?;
        if root.try_exists().map_err(|e| e.to_string())? {
            for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
                let dir = entry.map_err(|e| e.to_string())?.path();
                let Some(record) = recovery::load(&dir) else {
                    continue;
                };
                if record.progress.stage != "complete" {
                    jobs.push(RetainedJob {
                        age: record.age(),
                        id: RetainedId::Legacy(record.job_id),
                        title: record.plan.title,
                        bytes: usage(&dir)?,
                    });
                }
            }
        }
        jobs.sort_by_key(|job| std::cmp::Reverse(job.bytes));
        Ok(jobs)
    }

    pub fn delete_retained(&self, id: &RetainedId) -> Result<(), String> {
        match id {
            RetainedId::Download(id) => self.remove_entry(id, Removal::Unfinished),
            RetainedId::Legacy(id) => {
                let _lease = self.recovery_lease()?;
                let root = self.jobs_root();
                check_directory(&root)?;
                let dir = recovery::job_directory(&root, id).map_err(|e| e.to_string())?;
                let record = recovery::load(&dir).ok_or("This recovery is no longer available.")?;
                if record.progress.stage == "complete" {
                    return Err("This download has finished.".into());
                }
                remove_dir(&dir).map_err(|e| e.to_string())
            }
            RetainedId::Leftover(id) => {
                let queue = self.download_queue()?;
                if queue.active.as_ref() == Some(id)
                    || !load(&self.download_path(id)?).is_some_and(|item| item.saved())
                {
                    return Err("Check this download before removing temporary files.".into());
                }
                let root = self.download_cache_root();
                check_directory(&root)?;
                let dir = recovery::job_directory(&root, id).map_err(|e| e.to_string())?;
                remove_dir(&dir).map_err(|e| e.to_string())
            }
        }
    }
}

fn usage(root: &Path) -> Result<u64, String> {
    let mut pending = vec![root.to_owned()];
    let mut bytes = 0u64;
    while let Some(path) = pending.pop() {
        let metadata = match path.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        if metadata.is_dir() {
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                pending.push(entry.map_err(|e| e.to_string())?.path());
            }
        } else if metadata.is_file() {
            bytes = bytes.saturating_add(metadata.len());
        }
    }
    Ok(bytes)
}
