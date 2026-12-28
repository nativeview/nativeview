// region: start
use nativeview_drag_out::{
    DragOperation, DragOutAsyncBackend, DragOutItem, DragOutRequest, DragPreview, MemoryDragOut,
};

fn export_report(host: &MemoryDragOut) {
    host.queue_outcome(DragOperation::Copy, false);
    let req = DragOutRequest::new(
        vec![
            DragOutItem::file("/tmp/report.pdf"),
            DragOutItem::text("Quarterly report"),
        ],
        24.0,
        24.0,
    )
    .with_preview(DragPreview::badge("report.pdf", 1));
    host.start_drag(req, Box::new(|_res| {}));
}
// endregion: start

fn main() {
    export_report(&MemoryDragOut::new());
}
