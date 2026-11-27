use std::sync::mpsc;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use futures::future::{FutureExt, LocalBoxFuture};
use gpui::{App, AsyncApp};

type Job = Box<dyn FnOnce(AsyncApp) -> LocalBoxFuture<'static, ()> + Send>;

/// How an MCP connection's thread reaches the app's entities: a job runs on the interface thread, its answer
/// comes back over a channel. The interface thread itself never waits on one.
#[derive(Clone)]
pub struct Bridge(UnboundedSender<Job>);

impl Bridge {
    pub fn start(cx: &mut App) -> Self {
        let (jobs, mut received) = unbounded::<Job>();

        cx.spawn(async move |cx| {
            while let Some(job) = received.next().await {
                cx.foreground_executor().spawn(job(cx.clone())).detach();
            }
        })
        .detach();

        Self(jobs)
    }

    /// `None` when the app is gone or the job outlived `timeout`.
    pub fn run<T: Send + 'static>(
        &self,
        timeout: Duration,
        job: impl FnOnce(AsyncApp) -> LocalBoxFuture<'static, T> + Send + 'static,
    ) -> Option<T> {
        let (answer, answered) = mpsc::channel();
        let job: Job = Box::new(move |cx| {
            let work = job(cx);

            async move {
                let _ = answer.send(work.await);
            }
            .boxed_local()
        });

        self.0.unbounded_send(job).ok()?;
        answered.recv_timeout(timeout).ok()
    }

    /// A job nobody waits on.
    pub fn post(&self, job: impl FnOnce(&mut App) + Send + 'static) {
        let job: Job = Box::new(move |cx| {
            cx.update(job);

            async {}.boxed_local()
        });

        let _ = self.0.unbounded_send(job);
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    #[gpui::test]
    fn a_thread_gets_the_answer_of_a_job_run_on_the_interface_thread(cx: &mut TestAppContext) {
        cx.executor().allow_parking();

        let bridge = cx.update(Bridge::start);
        let asking = std::thread::spawn(move || {
            bridge.run(Duration::from_secs(5), |cx| {
                async move { cx.update(|cx| cx.has_global::<gpui_marker::Marker>()) }.boxed_local()
            })
        });

        cx.update(|cx| cx.set_global(gpui_marker::Marker));

        for _ in 0..200 {
            crate::testing::settle(&cx.executor());

            if asking.is_finished() {
                break;
            }

            std::thread::sleep(Duration::from_millis(5));
        }

        assert_eq!(asking.join().ok().flatten(), Some(true));
    }

    mod gpui_marker {
        pub struct Marker;

        impl gpui::Global for Marker {}
    }
}
