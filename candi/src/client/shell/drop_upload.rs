//! attach --remote: toasts for files dropped onto a pane and uploaded to the
//! server (see `crate::remote::drop_upload`). The upload runs on the stdin
//! reader thread; the shell only hears of it through loop events.

use super::*;
use crate::remote::drop_upload::DropUploadEvent;

/// An upload shorter than this shows no progress toast.
const PROGRESS_DELAY: std::time::Duration = std::time::Duration::from_secs(1);
/// The progress toast outlives the upload's own 30 s timeout.
const PROGRESS_TOAST: std::time::Duration = std::time::Duration::from_secs(45);
const FAILURE_TOAST: std::time::Duration = std::time::Duration::from_secs(8);
const NOTICE_CODE: &str = "drop_upload";

impl ClientShellState {
    /// Apply one upload event; true when the screen changed.
    pub(crate) fn drop_upload_event(
        &mut self,
        event: DropUploadEvent,
        now: std::time::Instant,
    ) -> bool {
        match event {
            DropUploadEvent::Started { label } => {
                self.drop_upload_progress = Some((label, now + PROGRESS_DELAY));
                false
            }
            DropUploadEvent::Finished => {
                self.drop_upload_progress = None;
                self.clear_drop_upload_notice()
            }
            DropUploadEvent::Failed { reason } => {
                self.drop_upload_progress = None;
                self.set_drop_upload_notice(
                    ClientEndpointNoticeKind::Rejected,
                    "File not uploaded",
                    format!("{reason}; pasted the local path instead"),
                    now + FAILURE_TOAST,
                );
                true
            }
        }
    }

    /// Show the progress toast once an upload has run for a moment.
    pub(crate) fn tick_drop_upload(&mut self, now: std::time::Instant) -> bool {
        let Some((_, show_at)) = self.drop_upload_progress.as_ref() else {
            return false;
        };
        if now < *show_at {
            return false;
        }
        let (label, _) = self.drop_upload_progress.take().expect("checked above");
        self.set_drop_upload_notice(
            ClientEndpointNoticeKind::Info,
            "Uploading",
            format!("Uploading {label} to server…"),
            now + PROGRESS_TOAST,
        );
        true
    }

    fn set_drop_upload_notice(
        &mut self,
        kind: ClientEndpointNoticeKind,
        title: &str,
        body: String,
        deadline: std::time::Instant,
    ) {
        self.visible_endpoint_notice = Some(ClientVisibleEndpointNotice {
            key: ClientEndpointNoticeKey {
                boot_id: NOTICE_CODE.into(),
                kind,
                code: NOTICE_CODE.into(),
            },
            title: title.to_owned(),
            body,
            deadline,
        });
    }

    /// Drop the upload's progress toast, leaving any other notice alone.
    fn clear_drop_upload_notice(&mut self) -> bool {
        if self
            .visible_endpoint_notice
            .as_ref()
            .is_some_and(|notice| notice.key.code == NOTICE_CODE)
        {
            self.visible_endpoint_notice = None;
            return true;
        }
        false
    }
}
