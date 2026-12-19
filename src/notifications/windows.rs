use super::{Event, Events, Notice, queue};
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::{Result, h},
};

// This worker runs on a dedicated current-thread runtime, including Drop.
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balance the successful RoInitialize on this same thread.
        unsafe { RoUninitialize() };
    }
}

pub(super) async fn run(_: bool, mut inbox: queue::Receiver<Notice>, events: Events) -> Result<()> {
    // SAFETY: this fresh thread has not initialized a different COM apartment.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let _apartment = Apartment;
    // Match the installed Start menu shortcut, never impersonate a system app.
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(h!("bluepe4u.Molt"))?;
    if notifier.Setting()? != NotificationSetting::Enabled {
        events.send(Event::Unavailable);
        return Ok(());
    }
    events.send(Event::Ready);
    while let Some(note) = events.next(&mut inbox).await {
        let title = note
            .title
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let xml = XmlDocument::new()?;
        xml.LoadXml(&format!(r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{}</text></binding></visual></toast>"#, note.message).into())?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        let click = events.clone();
        toast.Activated(&TypedEventHandler::new(move |_, _| {
            click.send(Event::Open(note.id));
            Ok(())
        }))?;
        notifier.Show(&toast)?;
    }
    Ok(())
}
