use eframe::egui::{Context, Theme};
use futures_lite::{StreamExt, future};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};
use zbus::{Connection, Proxy, zvariant::OwnedValue};

const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

pub(super) struct Watcher {
    schemes: Receiver<u32>,
    current: Option<u32>,
    stop: async_channel::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Watcher {
    pub(super) fn start(ctx: &Context) -> Self {
        let (send, schemes) = mpsc::channel();
        let (stop, stopped) = async_channel::bounded(1);
        let ctx = ctx.clone();
        let worker = thread::spawn(move || {
            async_io::block_on(future::race(
                async {
                    let _ = watch(&send, &ctx).await;
                },
                async {
                    let _ = stopped.recv().await;
                },
            ));
        });
        Self {
            schemes,
            current: None,
            stop,
            worker: Some(worker),
        }
    }

    pub(super) fn theme(&mut self, native: Option<Theme>) -> Option<Theme> {
        self.current = self.schemes.try_iter().last().or(self.current);
        match self.current {
            Some(1) => Some(Theme::Dark),
            Some(2) => Some(Theme::Light),
            // GNOME reports no preference for its default light appearance.
            Some(_) => native.or(Some(Theme::Light)),
            None => native,
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

async fn watch(send: &Sender<u32>, ctx: &Context) -> zbus::Result<()> {
    let connection = Connection::session().await?;
    let portal = Proxy::new(
        &connection,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )
    .await?;
    let mut changes = portal
        .receive_signal_with_args("SettingChanged", &[(0, NAMESPACE), (1, KEY)])
        .await?;

    // ReadAll has the same reply format across Settings portal versions.
    let settings: zbus::Result<HashMap<String, HashMap<String, OwnedValue>>> =
        portal.call("ReadAll", &([NAMESPACE].as_slice(),)).await;
    if let Ok(settings) = settings
        && let Some(value) = settings.get(NAMESPACE).and_then(|values| values.get(KEY))
        && let Ok(scheme) = u32::try_from(value)
    {
        publish(send, ctx, scheme);
    }

    while let Some(message) = changes.next().await {
        if let Ok((_, _, value)) = message.body().deserialize::<(&str, &str, OwnedValue)>()
            && let Ok(scheme) = u32::try_from(value)
        {
            publish(send, ctx, scheme);
        }
    }
    Ok(())
}

fn publish(send: &Sender<u32>, ctx: &Context, scheme: u32) {
    if send.send(scheme).is_ok() {
        ctx.request_repaint();
    }
}
