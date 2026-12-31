use super::*;

type Entry = (String, String, i64);

fn remember(entries: &mut Vec<Entry>, (thread, title): (&str, &str), now: i64, sent: bool) {
    if title.is_empty() || thread.is_empty() {
        return;
    }
    if let Some(existing) = entries.iter_mut().find(|e| e.0 == thread)
        && !sent
    {
        if existing.1 != title {
            existing.1 = title.into();
        }
        return;
    }
    entries.retain(|e| e.0 != thread);
    entries.insert(0, (thread.into(), title.into(), now));
    entries.truncate(200);
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .try_into()
        .unwrap_or(i64::MAX)
}

impl App {
    pub(super) fn remember_thread(&mut self, id: &str, (thread, title): (&str, &str), sent: bool) {
        if let Some(chat) = self.chat.chats.get(id)
            && !title.is_empty()
        {
            remember(
                self.preferences
                    .chat_history
                    .entry(chat.project.clone())
                    .or_default(),
                (thread, title),
                now(),
                sent,
            );
        }
    }

    pub(crate) fn chats_tool(&mut self, ui: &mut egui::Ui) {
        ui.heading("Chats");
        if !self.can_chat() {
            ui.weak("Chat needs a local project and a compatible session service.");
            return;
        }
        let Some(project) = self.selected.clone() else {
            return;
        };
        if ui.button("New chat").clicked() {
            self.open_new_chat(None)
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.chat.search)
                .hint_text("Search chats")
                .desired_width(f32::INFINITY),
        );
        let query = self.chat.search.trim().to_lowercase();
        let open: Vec<_> = self
            .chat_panes()
            .filter(|t| matches!(t,Tab::Chat{project:p,..} if *p==project))
            .cloned()
            .collect();
        let entries = self
            .preferences
            .chat_history
            .get(&project)
            .cloned()
            .unwrap_or_default();
        egui::ScrollArea::vertical()
            .id_salt(("chats", &project))
            .show(ui, |ui| {
                let mut group = "";
                for tab in &open {
                    let Tab::Chat { id, title, .. } = tab else {
                        continue;
                    };
                    let mut label = self.chat_title(id, title);
                    if self.chat.chats.get(id).is_some_and(|c| !c.draft.is_empty()) {
                        label.push_str(" · Draft")
                    }
                    if !label.to_lowercase().contains(&query) {
                        continue;
                    }
                    if group.is_empty() {
                        group = "Open";
                        ui.weak(group);
                    }
                    if ui.selectable_label(false, label).clicked() {
                        self.focus_sidebar_tab(ui.ctx(), &project, tab)
                    }
                }
                group = self.saved_chats(ui, (&open, entries), (&query, group));
                if group.is_empty() {
                    ui.weak(if query.is_empty() {
                        "No chats in this project."
                    } else {
                        "No matching chats."
                    });
                }
            });
    }

    /// Saved threads that are not open, under age headings. Returns the last
    /// heading painted.
    fn saved_chats(
        &mut self,
        ui: &mut egui::Ui,
        (open, entries): (&[Tab], Vec<Entry>),
        (query, mut group): (&str, &'static str),
    ) -> &'static str {
        let time = now();
        for (thread, title, stamp) in entries {
            if !title.to_lowercase().contains(query)
                || open
                    .iter()
                    .any(|t| matches!(t,Tab::Chat{thread:Some(s),..} if s==&thread))
            {
                continue;
            }
            let heading = match time.saturating_sub(stamp) {
                ..86400 => "Last 24 hours",
                86400..604800 => "Last 7 days",
                _ => "Older",
            };
            if heading != group {
                group = heading;
                ui.add_space(8.0);
                ui.weak(group);
            }
            if ui
                .push_id(&thread, |ui| ui.selectable_label(false, &title))
                .inner
                .clicked()
            {
                self.open_thread(None, Some(thread), title);
            }
        }
        group
    }
}

#[test]
fn polling_does_not_move_a_thread_but_sending_does() {
    let mut rows = vec![];
    remember(&mut rows, ("a", "First"), 1, false);
    remember(&mut rows, ("b", "Second"), 2, false);
    remember(&mut rows, ("a", "First"), 3, false);
    assert_eq!(rows[1].2, 1);
    remember(&mut rows, ("a", "First"), 4, true);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].2, 4);
}
