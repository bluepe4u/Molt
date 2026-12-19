use super::{Event, Events, Notice, queue};
use futures_lite::StreamExt;
use std::collections::HashMap;
use zbus::{
    Address, Proxy, Result, address::transport::Transport, connection::Builder, zvariant::Value,
};

const SERVICE: &str = "org.freedesktop.Notifications";

pub(super) async fn run(_: bool, mut inbox: queue::Receiver<Notice>, events: Events) -> Result<()> {
    // Freedesktop has no separate permission prompt. Require a local session
    // bus and a server that can actually report a default-action click.
    let address = Address::session()?;
    if !matches!(address.transport(), Transport::Unix(_)) {
        events.send(Event::Unavailable);
        return Ok(());
    }
    let bus = Builder::address(address)?.build().await?;
    let proxy = Proxy::new(&bus, SERVICE, "/org/freedesktop/Notifications", SERVICE).await?;
    let caps: Vec<String> = proxy.call("GetCapabilities", &()).await?;
    if !caps.iter().any(|c| c == "actions") {
        events.send(Event::Unavailable);
        return Ok(());
    }
    // Subscribe before showing the first banner to catch immediate clicks.
    let mut signals = proxy.receive_all_signals().await?;
    let mut targets = HashMap::new();
    events.send(Event::Ready);
    loop {
        tokio::select! {
            note = events.next(&mut inbox) => {
                let Some(note) = note else {return Ok(())};
                let hints = HashMap::from([("desktop-entry", Value::from("molt"))]);
                let id: u32 = proxy.call("Notify", &("Molt", 0_u32, "", note.title, note.message,
                    vec!["default", "Open Molt"], hints, -1_i32)).await?;
                targets.insert(id, note.id);
            }
            signal = signals.next() => {
                let Some(signal) = signal else {events.send(Event::Unavailable); return Ok(())};
                match signal.header().member().map(|m| m.as_str()) {
                    Some("ActionInvoked") => {
                        if let Ok((id, action)) = signal.body().deserialize::<(u32, String)>()
                            && action == "default" && let Some(chat) = targets.remove(&id) {
                            events.send(Event::Open(chat));
                        }
                    }
                    Some("NotificationClosed") => {
                        if let Ok((id, _)) = signal.body().deserialize::<(u32, u32)>() {
                            targets.remove(&id);
                        }
                    }
                    _ => ()
                }
            }
        }
    }
}
