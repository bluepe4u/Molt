//! The system's light or dark setting, for a theme that follows it.
//!
//! winit reports it on macOS and Windows and wakes the window when it changes.
//! On Linux it comes from the freedesktop settings portal, read on its own
//! thread, which sleeps between changes and ends when nothing follows it.
use eframe::egui::{Context, Theme};

#[derive(Default)]
pub struct Appearance {
    #[cfg(target_os = "linux")]
    portal: Option<tokio::sync::watch::Receiver<Option<Theme>>>,
}

impl Appearance {
    /// Nothing until the system has answered. Call only while following it.
    pub fn theme(&mut self, ctx: &Context) -> Option<Theme> {
        #[cfg(target_os = "linux")]
        if ctx.system_theme().is_none() && !cfg!(test) {
            let portal = self.portal.get_or_insert_with(|| linux::watch(ctx));
            return *portal.borrow();
        }
        ctx.system_theme()
    }

    /// Whether the system gave no answer, or stopped reporting changes.
    pub fn unavailable(&self, ctx: &Context) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(portal) = &self.portal {
            return portal.has_changed().is_err();
        }
        ctx.system_theme().is_none()
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use futures_lite::{StreamExt, future::block_on};
    use tokio::sync::watch::{Receiver, Sender, channel};
    use zbus::{
        Address, Proxy, Result,
        address::transport::Transport,
        connection::Builder,
        zvariant::{OwnedValue, Value},
    };

    const NAMESPACE: &str = "org.freedesktop.appearance";
    const KEY: &str = "color-scheme";

    pub(super) fn watch(ctx: &Context) -> Receiver<Option<Theme>> {
        let (tx, rx) = channel(None);
        let ctx = ctx.clone();
        // A thread that cannot start drops the sender, which reads as unavailable.
        let _ = std::thread::Builder::new()
            .name("appearance".into())
            .spawn(move || {
                let _ = block_on(follow(&tx, &ctx));
                drop(tx);
                ctx.request_repaint();
            });
        rx
    }

    async fn follow(tx: &Sender<Option<Theme>>, ctx: &Context) -> Result<()> {
        // As for notifications, only a local session bus.
        let address = Address::session()?;
        if !matches!(address.transport(), Transport::Unix(_)) {
            return Ok(());
        }
        let bus = Builder::address(address)?.build().await?;
        let portal = Proxy::new(
            &bus,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )
        .await?;
        // Subscribe first, so a change during the first read is not lost.
        let mut changes = portal
            .receive_signal_with_args("SettingChanged", &[(0, NAMESPACE), (1, KEY)])
            .await?;
        let now: OwnedValue = portal.call("Read", &(NAMESPACE, KEY)).await?;
        let publish = |value: &Value| {
            tx.send_replace(theme(value));
            ctx.request_repaint();
        };
        publish(&now);
        loop {
            tokio::select! {
                () = tx.closed() => return Ok(()),
                change = changes.next() => {
                    let Some(change) = change else { return Ok(()) };
                    let body = change.body();
                    let (_, _, value): (String, String, Value) = body.deserialize()?;
                    publish(&value);
                }
            }
        }
    }

    /// 1 prefers dark and 2 prefers light. The portal asks callers to read any
    /// other number as 0, no preference, which desktops send for plain light.
    fn theme(value: &Value) -> Option<Theme> {
        match value {
            Value::U32(1) => Some(Theme::Dark),
            Value::U32(_) => Some(Theme::Light),
            // Read wraps its answer twice. The change signal does not.
            Value::Value(inner) => theme(inner),
            _ => None,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn portal_values_map_to_a_theme_or_nothing() {
            for (number, expected) in [
                (0, Theme::Light),
                (1, Theme::Dark),
                (2, Theme::Light),
                (9, Theme::Light),
            ] {
                let value = Value::U32(number);
                assert_eq!(theme(&value), Some(expected));
                assert_eq!(theme(&Value::Value(Box::new(value))), Some(expected));
            }
            assert_eq!(theme(&Value::from("dark")), None);
        }
    }
}
