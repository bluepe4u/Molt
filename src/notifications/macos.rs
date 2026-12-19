use super::{Event, Events, Notice, queue};
use mac_usernotifications::{
    AuthorizationStatus, Notification, get_notification_settings, request_auth,
};
use std::time::Duration;

pub(super) async fn run(
    prompt: bool,
    mut inbox: queue::Receiver<Notice>,
    events: Events,
) -> Result<(), ()> {
    // UNUserNotificationCenter requires the signed .app. The crate checks for
    // a bundle before calling it; never borrow another app's identity.
    let settings = get_notification_settings().await.map_err(|_| ())?;
    let allowed = match settings.authorization_status {
        AuthorizationStatus::Authorized => true,
        AuthorizationStatus::NotDetermined if prompt => request_auth().await.map_err(|_| ())?,
        _ => false,
    };
    if !allowed {
        return Err(());
    }
    events.send(Event::Ready);
    while let Some(note) = events.next(&mut inbox).await {
        let notification = Notification::new()
            .title(note.title)
            .message(note.message)
            // Use the delegate + one-shot expiry, not the crate's default
            // periodic check for dismissal of buttonless notifications.
            .timeout(Duration::from_secs(86400));
        let handle = notification.send().await.map_err(|_| ())?;
        let events = events.clone();
        tokio::spawn(async move {
            if handle.response().await.is_ok_and(|r| r.is_default_action()) {
                events.send(Event::Open(note.id));
            }
        });
    }
    Ok(())
}
