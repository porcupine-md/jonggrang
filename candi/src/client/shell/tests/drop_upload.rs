use super::*;
use crate::remote::drop_upload::DropUploadEvent;
use std::time::{Duration, Instant};

fn shell() -> ClientShellState {
    ClientShellState::new(ClientShellConfig::from_config(&Config::default()))
}

#[test]
fn failed_drop_upload_shows_the_reason() {
    let mut state = shell();
    let now = Instant::now();
    assert!(!state.drop_upload_event(
        DropUploadEvent::Started {
            label: "x.png".into()
        },
        now
    ));
    assert!(state.drop_upload_event(
        DropUploadEvent::Failed {
            reason: "x.png is 73 MB (max 50 MB)".into()
        },
        now
    ));
    let notice = state.visible_endpoint_notice.as_ref().expect("toast");
    assert_eq!(notice.key.kind, ClientEndpointNoticeKind::Rejected);
    assert_eq!(
        notice.body,
        "x.png is 73 MB (max 50 MB); pasted the local path instead"
    );
    // The failure replaced the pending progress toast for good.
    assert!(!state.tick_drop_upload(now + Duration::from_secs(5)));
}

#[test]
fn fast_drop_upload_shows_no_toast() {
    let mut state = shell();
    let now = Instant::now();
    state.drop_upload_event(
        DropUploadEvent::Started {
            label: "x.png".into(),
        },
        now,
    );
    assert!(!state.tick_drop_upload(now + Duration::from_millis(300)));
    assert!(!state.drop_upload_event(DropUploadEvent::Finished, now + Duration::from_millis(400)));
    assert!(!state.tick_drop_upload(now + Duration::from_secs(5)));
    assert!(state.visible_endpoint_notice.is_none());
}

#[test]
fn slow_drop_upload_shows_progress_until_it_finishes() {
    let mut state = shell();
    let now = Instant::now();
    state.drop_upload_event(
        DropUploadEvent::Started {
            label: "2 files".into(),
        },
        now,
    );
    assert!(state.tick_drop_upload(now + Duration::from_millis(1100)));
    let notice = state.visible_endpoint_notice.as_ref().expect("progress");
    assert_eq!(notice.body, "Uploading 2 files to server…");
    assert!(state.drop_upload_event(DropUploadEvent::Finished, now + Duration::from_secs(3)));
    assert!(state.visible_endpoint_notice.is_none());
}
