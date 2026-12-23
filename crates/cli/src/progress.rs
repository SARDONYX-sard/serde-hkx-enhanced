//! Work on many files in parallel.
use crate::error::{Error, Result};
use std::{
    io::{IsTerminal as _, Write as _, stderr},
    panic::resume_unwind,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

/// Calls `work` for all files in parallel, and shows how far it is. The results have the order of `files`.
pub fn for_each<F: Sync, T: Send>(
    files: &[F],
    work: impl Fn(&F) -> Result<T> + Sync,
) -> Vec<Result<T>> {
    let threads = match thread::available_parallelism() {
        Ok(threads) => threads.get().min(files.len()),
        Err(_) => 1,
    };
    let progress = Progress::new(files.len());
    let next = AtomicUsize::new(0);
    let run = || {
        let mut results = Vec::new();
        loop {
            let index = next.fetch_add(1, Relaxed);
            let Some(file) = files.get(index) else {
                return results;
            };
            let result = work(file);
            progress.add(result.is_err());
            results.push((index, result));
        }
    };

    let mut results = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(run)).collect();
        let mut results = Vec::with_capacity(files.len());
        for worker in workers {
            match worker.join() {
                Ok(part) => results.extend(part),
                Err(panic) => resume_unwind(panic),
            }
        }
        results
    });
    progress.finish();
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

/// `paths`: of the files of `results`
///
/// # Errors
/// At least one file has an error.
pub fn failures<'p, T>(
    paths: impl IntoIterator<Item = &'p Path>,
    results: Vec<Result<T>>,
) -> Result<()> {
    let total = results.len();
    let errors: Vec<(PathBuf, Error)> = paths
        .into_iter()
        .zip(results)
        .filter_map(|(path, result)| Some((path.to_path_buf(), result.err()?)))
        .collect();
    match errors.is_empty() {
        true => Ok(()),
        false => Err(Error::Files { total, errors }),
    }
}

/// One line in the terminal. e.g. `[12s] 345/678 files, 0 failed`
pub struct Progress {
    total: usize,
    done: AtomicUsize,
    failed: AtomicUsize,
    start: Instant,
    /// When the line was shown last. `None`: the output is not a terminal.
    shown: Option<Mutex<Instant>>,
}

impl Progress {
    const INTERVAL: Duration = Duration::from_millis(100);

    pub fn new(total: usize) -> Self {
        let start = Instant::now();
        Self {
            total,
            done: AtomicUsize::new(0),
            failed: AtomicUsize::new(0),
            start,
            shown: stderr().is_terminal().then(|| Mutex::new(start)),
        }
    }

    pub fn add(&self, has_failed: bool) {
        self.done.fetch_add(1, Relaxed);
        self.failed.fetch_add(usize::from(has_failed), Relaxed);
        // Another thread has the lock: it shows the line, so there is no need to wait.
        if let Some(shown) = &self.shown
            && let Ok(mut shown) = shown.try_lock()
            && shown.elapsed() >= Self::INTERVAL
        {
            *shown = Instant::now();
            self.show("");
        }
    }

    pub fn finish(&self) {
        if self.shown.is_some() {
            self.show("\n");
        }
    }

    fn show(&self, end: &str) {
        let (done, failed) = (self.done.load(Relaxed), self.failed.load(Relaxed));
        let (seconds, total) = (self.start.elapsed().as_secs(), self.total);
        // The work does not fail only because this cannot be shown.
        let _ = write!(
            stderr(),
            "\r[{seconds}s] {done}/{total} files, {failed} failed{end}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_have_the_order_of_the_paths() {
        let paths: Vec<_> = (0..100).map(|i| PathBuf::from(i.to_string())).collect();
        let results = for_each(&paths, |path| match path.ends_with("7") {
            true => Err(Error::BytesToStdout),
            false => Ok(path.clone()),
        });
        for (path, result) in paths.iter().zip(&results) {
            assert!(result.as_ref().is_ok_and(|same| same == path) || path.ends_with("7"));
        }
        let error = failures(paths.iter().map(PathBuf::as_path), results)
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("1 of 100 files failed:\n- 7:"), "{error}");
        assert!(for_each(&[(); 0], |()| Ok(())).is_empty());
    }
}
