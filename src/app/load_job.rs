//! A file opened (a project, a template to edit), read on a thread of its own with a progress
//! window: images take a moment to decode.

use super::*;

/// Something being read on a thread of its own: canceled when dropped.
pub(super) struct LoadJob<T> {
    job: Option<JoinHandle<Result<Option<T>, String>>>,
    progress: export::Progress,
    started: Instant,
    /// The progress window's title.
    title: &'static str,
    /// What is said when its thread panics.
    stopped: &'static str,
}

impl<T> Drop for LoadJob<T> {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

/// What reading gave.
pub(super) enum Loaded<T> {
    Read(Box<T>),
    Canceled,
    /// Why it couldn't be read.
    Failed(String),
}

impl<T: Send + 'static> LoadJob<T> {
    /// Starts `read` on a thread of its own: it says how far it is in the progress given,
    /// and gives `None` once canceled there.
    pub(super) fn start(
        title: &'static str,
        stopped: &'static str,
        read: impl FnOnce(&export::Progress) -> Result<Option<T>, String> + Send + 'static,
    ) -> Self {
        let progress = export::Progress::default();
        let shared = progress.clone();
        Self {
            job: Some(std::thread::spawn(move || read(&shared))),
            progress,
            started: Instant::now(),
            title,
            stopped,
        }
    }

    /// Waits for it to finish, at most `time`: what is read quickly shows no window.
    pub(super) fn wait(&self, time: Duration) {
        let end = Instant::now() + time;
        while self.job.as_ref().is_some_and(|j| !j.is_finished()) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// What reading gave, once its thread has finished; `None` while it runs. Canceled
    /// once Cancel was clicked, even when the thread had read it all by then.
    pub(super) fn poll(&mut self) -> Option<Loaded<T>> {
        if self.job.as_ref().is_some_and(|j| !j.is_finished()) {
            return None;
        }
        let canceled = self.progress.is_canceled();
        Some(match self.job.take().map(JoinHandle::join) {
            Some(Ok(Ok(Some(_)))) if canceled => Loaded::Canceled,
            Some(Ok(Ok(Some(read)))) => Loaded::Read(Box::new(read)),
            Some(Ok(Ok(None))) => Loaded::Canceled,
            Some(Ok(Err(e))) => Loaded::Failed(e),
            Some(Err(_)) | None => Loaded::Failed(self.stopped.to_owned()),
        })
    }

    /// The window shown while it runs, as while exporting: what it is doing, a progress
    /// bar, the time taken and Cancel. Modal: nothing can be changed meanwhile.
    pub(super) fn window(&self, ctx: &egui::Context) {
        let (fraction, stage) = self.progress.get();
        let canceling = self.progress.is_canceled();
        let seconds = self.started.elapsed().as_secs_f32();
        let mut cancel = false;
        crate::app::dialog(ctx, "load-progress").show(ctx, |ui| {
            let progress = (stage.as_str(), fraction);
            cancel = crate::ui::progress::window(ui, self.title, progress, seconds, canceling);
        });
        if cancel {
            self.progress.cancel();
        }
    }

    #[cfg(test)]
    pub(super) fn progress(&self) -> export::Progress {
        self.progress.clone()
    }
}
