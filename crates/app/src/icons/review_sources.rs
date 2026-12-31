//! Bundled theme-tinted glyphs for Git stage verbs, diff review notes,
//! the Flows tool window stripe, the Find in Files filter toggle and the
//! Browser Pick element action, the composer dictation button, the inbox
//! Reply action, the reader and maximize buttons (the main table in
//! `ui_sources` is full).

use eframe::egui;

use super::SourceTable;

pub(super) static REVIEW_SOURCES: SourceTable = &[
    (
        "Minus",
        egui::include_image!("../../assets/icons/minus.svg"),
    ),
    (
        "Undo2",
        egui::include_image!("../../assets/icons/undo-2.svg"),
    ),
    (
        "MessageSquarePlus",
        egui::include_image!("../../assets/icons/message-square-plus.svg"),
    ),
    ("Send", egui::include_image!("../../assets/icons/send.svg")),
    (
        "Workflow",
        egui::include_image!("../../assets/icons/workflow.svg"),
    ),
    (
        "Funnel",
        egui::include_image!("../../assets/icons/funnel.svg"),
    ),
    (
        "SquareDashedMousePointer",
        egui::include_image!("../../assets/icons/square-dashed-mouse-pointer.svg"),
    ),
    ("Mic", egui::include_image!("../../assets/icons/mic.svg")),
    (
        "Reply",
        egui::include_image!("../../assets/icons/reply.svg"),
    ),
    (
        "BookOpen",
        egui::include_image!("../../assets/icons/book-open.svg"),
    ),
    (
        "Maximize2",
        egui::include_image!("../../assets/icons/maximize-2.svg"),
    ),
    (
        "Minimize2",
        egui::include_image!("../../assets/icons/minimize-2.svg"),
    ),
    (
        "ArrowDownToLine",
        egui::include_image!("../../assets/icons/arrow-down-to-line.svg"),
    ),
];
