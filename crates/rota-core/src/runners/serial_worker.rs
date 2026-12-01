use std::sync::{Mutex, mpsc};
use std::time::Duration;

type Job = Box<dyn FnOnce() + Send>;

/// Runs one run's blocking `screen` work in order on its own thread, so Stop, Send and answers
/// return to the caller (often the main thread) at once. Jobs run in the order they were queued.
#[derive(Default)]
pub struct SerialWorker {
    sender: Mutex<Option<mpsc::Sender<Job>>>,
}

impl SerialWorker {
    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.sender().send(Box::new(job));
    }

    /// Queues `job` once `delay` has passed, without holding up the jobs queued meanwhile.
    pub fn run_after(&self, delay: Duration, job: impl FnOnce() + Send + 'static) {
        let sender = self.sender();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let _ = sender.send(Box::new(job));
        });
    }

    /// The queue's thread starts with its first job and ends once the worker and its timers are gone.
    fn sender(&self) -> mpsc::Sender<Job> {
        let mut guard = self.sender.lock().unwrap();
        guard
            .get_or_insert_with(|| {
                let (sender, receiver) = mpsc::channel::<Job>();
                std::thread::spawn(move || {
                    for job in receiver {
                        job();
                    }
                });
                sender
            })
            .clone()
    }
}
