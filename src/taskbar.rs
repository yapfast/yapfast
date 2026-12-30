//! Numeric badges for Linux panels that listen for Unity LauncherEntry updates.

use std::{
    collections::HashMap,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
};

use zbus::{blocking::Connection, zvariant::Value};

pub struct Badge {
    worker: Option<(Sender<i64>, JoinHandle<()>)>,
}

impl Badge {
    pub fn start() -> Self {
        let (counts, pending) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("yapfast-taskbar".into())
            .spawn(move || {
                // Keep the same sender alive between updates. Some docks clear
                // the badge as soon as that sender leaves the session bus.
                let result = (|| {
                    let bus = Connection::session()?;
                    let launcher = format!("application://{}.desktop", crate::APP_ID);
                    while let Ok(count) = pending.recv() {
                        let count = pending.try_iter().last().unwrap_or(count);
                        update(&bus, &launcher, count)?;
                    }
                    update(&bus, &launcher, 0)
                })();
                if let Err(error) = result {
                    tracing::debug!(%error, "could not update the launcher badge");
                }
            });
        match worker {
            Ok(worker) => Self {
                worker: Some((counts, worker)),
            },
            Err(error) => {
                tracing::debug!(%error, "could not start the launcher badge");
                Self { worker: None }
            }
        }
    }

    pub fn show(&self, count: i64) {
        if let Some((counts, _)) = &self.worker {
            let _ = counts.send(count);
        }
    }
}

impl Drop for Badge {
    fn drop(&mut self) {
        if let Some((counts, worker)) = self.worker.take() {
            drop(counts);
            let _ = worker.join();
        }
    }
}

fn update(bus: &Connection, launcher: &str, count: i64) -> zbus::Result<()> {
    let properties = HashMap::from([
        ("count", Value::from(count)),
        ("count-visible", Value::from(count > 0)),
    ]);
    bus.emit_signal(
        None::<()>,
        "/io/github/yapfast/Yapfast/LauncherEntry",
        "com.canonical.Unity.LauncherEntry",
        "Update",
        &(launcher, properties),
    )
}
