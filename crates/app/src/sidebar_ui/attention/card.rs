//! The attention card: two lines. Line 1: status glyph, session label,
//! project and age; the action buttons take the age's place while the
//! pointer is on the card or the keyboard is in it. Line 2: brand glyph and
//! the notice text, one line with an ellipsis. Agent notices and terminal
//! notices share this painter through [`CardFace`].
use super::*;

/// Height of the notice line under the title row (matches the action buttons).
const NOTICE_LINE: f32 = ATTENTION_ACTION_SIZE;
/// Card padding: horizontal, vertical.
const PAD: egui::Vec2 = egui::vec2(6.0, 3.0);
/// The brand glyph on the notice line.
const BRAND_SIZE: f32 = 12.0;
/// Height of the "This event has resolved." line.
const RESOLVED_LINE: f32 = 18.0;
/// Minimum notice preview width kept beside labeled action buttons.
const MIN_NOTICE: f32 = 80.0;

/// The glyph at the start of line 1, with its hover text.
#[derive(Clone, Copy)]
pub(super) struct CardGlyph {
    pub icon: &'static str,
    pub tint: Color32,
    pub label: &'static str,
    pub detail: &'static str,
}

impl CardGlyph {
    /// The glyph of an agent state.
    pub(super) fn state(state: AgentState, theme: &AppearanceConfig) -> Self {
        Self {
            icon: attention_status_icon(state),
            tint: state_color(state, theme),
            label: state.label(),
            detail: attention_status_detail(state),
        }
    }
}

/// What one card shows, whatever raised it.
pub(super) struct CardFace<'a> {
    pub theme: &'a AppearanceConfig,
    pub session_id: &'a str,
    pub session: Option<&'a Session>,
    pub project: Option<&'a str>,
    pub selected: bool,
    pub highlight: bool,
    pub state: Option<AgentState>,
    pub glyph: CardGlyph,
    /// When the event happened; no age shows without it.
    pub created: Option<u64>,
    /// The plain notice text on line 2.
    pub text: String,
    pub resolved: bool,
    pub brand_icon: Option<&'static str>,
    pub brand_label: Option<&'a str>,
    /// Brand glyphs carry their own colors and take white (left as-is);
    /// a plain Lucide glyph takes the icon color.
    pub brand_tint: Color32,
    pub pinned: bool,
    pub usage: &'a [String],
    /// Further notices folded into this card.
    pub extra: &'a [Notification],
    /// Prefix of the test-support targets: `agent` or `terminal`.
    pub target: &'static str,
}

/// The card's verbs: its buttons, then its keys and context menu.
pub(super) struct CardVerbs<K, M> {
    pub buttons: Vec<CardButton>,
    pub keys: K,
    pub menu: M,
}

fn status_glyph(ui: &mut egui::Ui, glyph: CardGlyph) -> egui::Response {
    // An exact button, not `Button::image`: the button minimum follows
    // `interact_size` and inflated this glyph past the 22px row.
    let response = appearance::toolbar_button(ui).on_hover_ui(|ui| {
        ui.set_max_width(240.0);
        ui.colored_label(glyph.tint, glyph.label);
        ui.label(glyph.detail);
    });
    appearance::paint_centered_icon(appearance::PaintCenteredIconInput {
        ui,
        rect: response.rect,
        icon: glyph.icon,
        size: 14.0,
        tint: glyph.tint,
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, glyph.label));
    response
}

pub(super) use super::card_actions::CardButton;
use super::card_actions::{
    ActionsInput, action_buttons, attention_actions, buttons_width, card_keys, card_menu,
};

/// One line of text cut with an ellipsis at `width`.
fn one_line(
    ui: &egui::Ui,
    parts: &[(&str, f32, Color32)],
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    for (text, size, color) in parts {
        job.append(
            text,
            0.0,
            egui::TextFormat::simple(egui::FontId::proportional(*size), *color),
        );
    }
    job.wrap.max_width = width.max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.painter().layout_job(job)
}

pub(crate) fn attention_card(ui: &mut egui::Ui, input: AttentionCard<'_>) -> AttentionAction {
    attention_card_in(ui, input, None)
}

/// An [`attention_card`] that names the session's project on line 1.
pub(crate) fn attention_card_in(
    ui: &mut egui::Ui,
    input: AttentionCard<'_>,
    project: Option<&str>,
) -> AttentionAction {
    ui.push_id(("attention-card", &input.notice.session_id), |ui| {
        let notice = input.notice;
        let face = CardFace {
            theme: input.theme,
            session_id: &notice.session_id,
            session: input.session,
            project,
            selected: input.selected,
            highlight: input.highlight,
            state: (!notice.resolved).then_some(notice.state),
            glyph: CardGlyph::state(notice.state, input.theme),
            created: Some(notice.created),
            text: notice_preview(&notice.summary),
            resolved: notice.resolved,
            brand_icon: input.brand_icon,
            brand_label: input.brand_label,
            brand_tint: Color32::WHITE,
            pinned: input.pinned,
            usage: input.usage,
            extra: input.group_extra,
            target: "agent",
        };
        let verbs = CardVerbs {
            buttons: action_buttons(&input),
            keys: |ui: &egui::Ui| card_keys(ui, &input),
            menu: |card: &egui::Response| card_menu(card, &input),
        };
        paint_card(ui, &face, verbs).0
    })
    .inner
}

fn card_height(resolved: bool) -> f32 {
    PAD.y * 2.0 + ATTENTION_ACTION_SIZE + NOTICE_LINE + if resolved { RESOLVED_LINE } else { 0.0 }
}

/// The card frame: hover fill, and an accent, selection or border line.
fn paint_card_frame(ui: &egui::Ui, face: &CardFace<'_>, rect: egui::Rect, hovered: bool) {
    let theme = face.theme;
    let stroke = if face.highlight {
        egui::Stroke::new(1.0, appearance::color(&theme.accent))
    } else if face.selected {
        egui::Stroke::new(1.0, appearance::color(&theme.selection))
    } else {
        egui::Stroke::new(theme.border_width, appearance::color(&theme.border))
    };
    let fill = appearance::color(if hovered { &theme.hover } else { &theme.window });
    ui.painter().rect(
        rect,
        appearance::RADIUS_MEDIUM,
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    if matches!(
        face.state,
        Some(AgentState::WaitingInput | AgentState::WaitingPermission | AgentState::Failed)
    ) {
        let bar = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 1.0, rect.top() + 3.0),
            egui::pos2(rect.left() + 3.0, rect.bottom() - 3.0),
        );
        ui.painter()
            .rect_filled(bar, appearance::RADIUS_XSMALL, face.glyph.tint);
    }
}

fn paint_resolved_line(ui: &egui::Ui, left: f32, line1_bottom: f32) {
    ui.painter().text(
        egui::pos2(left, line1_bottom + NOTICE_LINE + RESOLVED_LINE * 0.5),
        egui::Align2::LEFT_CENTER,
        "This event has resolved.",
        egui::FontId::proportional(appearance::FONT_CAPTION),
        ui.visuals().weak_text_color(),
    );
}

/// Paints one card and returns its action and its rect.
pub(super) fn paint_card<K, M>(
    ui: &mut egui::Ui,
    face: &CardFace<'_>,
    verbs: CardVerbs<K, M>,
) -> (AttentionAction, egui::Rect)
where
    K: FnOnce(&egui::Ui) -> AttentionAction,
    M: FnOnce(&egui::Response) -> AttentionAction,
{
    let height = card_height(face.resolved);
    let rect = egui::Rect::from_min_size(
        ui.next_widget_position(),
        egui::vec2(ui.available_width(), height),
    );
    if !face.resolved && skip_clipped_row(ui, height) {
        return (AttentionAction::None, rect);
    }
    // The card is registered before its glyph and buttons, so they sit on
    // top of it in egui and keep their own clicks.
    let card_id = ui.scope_id().with("card");
    let CardVerbs {
        buttons,
        keys,
        menu,
    } = verbs;
    let keyboard_inside = focus_inside(ui, card_id, &buttons);
    // Read before the card takes input, so Space peeks instead of clicking.
    let key_action = if keyboard_inside {
        keys(ui)
    } else {
        AttentionAction::None
    };
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), height));
    let card = ui.interact(rect, card_id, egui::Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    paint_card_frame(ui, face, rect, hovered);
    appearance::paint_focus(ui, &card);
    let inner = rect.shrink2(PAD);
    let line1 =
        egui::Rect::from_min_size(inner.min, egui::vec2(inner.width(), ATTENTION_ACTION_SIZE));
    let glyph = paint_glyph(ui, face, line1);
    paint_title_row(ui, face, line1, glyph.rect.right() + 4.0);
    let action = paint_notice_line(
        ui,
        NoticeLine {
            face,
            card: card.id,
            line1,
            show: hovered || keyboard_inside,
            buttons,
        },
    );
    if face.resolved {
        paint_resolved_line(ui, inner.left(), line1.bottom());
    }
    let card = card_hover(card, face);
    let menu_action = menu(&card);
    let action = [action, key_action, menu_action]
        .into_iter()
        .find(|action| *action != AttentionAction::None)
        .unwrap_or(if card.clicked() || glyph.clicked() {
            AttentionAction::Go
        } else {
            AttentionAction::None
        });
    (action, rect)
}

/// Whether keyboard focus is on the card or one of its buttons.
fn focus_inside(ui: &egui::Ui, card_id: egui::Id, buttons: &[CardButton]) -> bool {
    ui.memory(|memory| memory.focused()).is_some_and(|id| {
        id == card_id
            || buttons
                .iter()
                .any(|(_, _, name, _)| card_id.with(*name) == id)
    })
}

/// Paints the status glyph at the start of the title line.
fn paint_glyph(ui: &mut egui::Ui, face: &CardFace<'_>, line1: egui::Rect) -> egui::Response {
    let glyph = ui
        .scope_builder(
            egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                line1.min,
                egui::Vec2::splat(ATTENTION_ACTION_SIZE),
            )),
            |ui| status_glyph(ui, face.glyph),
        )
        .inner;
    #[cfg(feature = "test-support")]
    diagnostics::record(
        ui.ctx(),
        &format!("{}-status:{}", face.target, face.session_id),
        glyph.rect,
    );
    glyph
}

/// Session label, project and age on line 1 (never crushed by hover buttons).
fn paint_title_row(ui: &egui::Ui, face: &CardFace<'_>, line1: egui::Rect, title_left: f32) {
    let tint = face.glyph.tint;
    let age = face
        .created
        .map(|created| crate::agent_presence::short_age(created, now()));
    let age_width = age.as_ref().map_or(0.0, |age| {
        ui.painter()
            .layout_no_wrap(
                age.clone(),
                egui::FontId::proportional(appearance::FONT_CAPTION),
                tint,
            )
            .size()
            .x
            + 6.0
    });
    let title_rect = egui::Rect::from_min_max(
        egui::pos2(title_left, line1.top()),
        egui::pos2((line1.right() - age_width).max(title_left), line1.bottom()),
    );
    paint_title_text(ui, face, title_rect);
    #[cfg(feature = "test-support")]
    diagnostics::record(
        ui.ctx(),
        &format!("{}-row:{}", face.target, face.session_id),
        title_rect,
    );
    if let Some(age) = age {
        ui.painter().text(
            egui::pos2(line1.right(), line1.center().y),
            egui::Align2::RIGHT_CENTER,
            age,
            egui::FontId::proportional(appearance::FONT_CAPTION),
            tint,
        );
    }
}

/// "label · project · N events" in `rect`, cut with an ellipsis.
fn paint_title_text(ui: &egui::Ui, face: &CardFace<'_>, rect: egui::Rect) {
    let label = face
        .session
        .map_or("Unknown session", |session| session.label.as_str());
    let weak = ui.visuals().weak_text_color();
    let mut project = face
        .project
        .map(|name| format!(" · {name}"))
        .unwrap_or_default();
    if face.pinned {
        project.push_str(" · pinned");
    }
    let events = if face.extra.is_empty() {
        String::new()
    } else {
        format!(" · {} events", face.extra.len().saturating_add(1))
    };
    let small = appearance::FONT_SMALL;
    let title = one_line(
        ui,
        &[
            (label, small, ui.visuals().text_color()),
            (&project, small, weak),
            (&events, small, weak),
        ],
        rect.width(),
    );
    ui.painter().galley(
        egui::pos2(rect.left(), rect.center().y - title.size().y * 0.5),
        title,
        ui.visuals().text_color(),
    );
}

struct NoticeLine<'a> {
    face: &'a CardFace<'a>,
    card: egui::Id,
    line1: egui::Rect,
    show: bool,
    buttons: Vec<CardButton>,
}

/// Line 2: the brand glyph, tinted waiting lead-in, notice text, and
/// right-aligned hover/focus action buttons (or usage chips at rest).
fn paint_notice_line(ui: &egui::Ui, row: NoticeLine<'_>) -> AttentionAction {
    let NoticeLine {
        face,
        card,
        line1,
        show,
        buttons,
    } = row;
    let line = egui::Rect::from_min_size(
        egui::pos2(line1.left(), line1.bottom()),
        egui::vec2(line1.width(), NOTICE_LINE),
    );
    let mut left = line.left() + 2.0;
    if let Some(brand) = face.brand_icon {
        appearance::paint_centered_icon(appearance::PaintCenteredIconInput {
            ui,
            rect: egui::Rect::from_min_size(
                egui::pos2(left, line.center().y - BRAND_SIZE * 0.5),
                egui::Vec2::splat(BRAND_SIZE),
            ),
            icon: brand,
            size: BRAND_SIZE,
            tint: face.brand_tint,
        });
        left += BRAND_SIZE + 4.0;
    }
    let labels = line.right() - buttons_width(ui, &buttons, true) - left >= MIN_NOTICE;
    let actions_rect = egui::Rect::from_min_max(
        egui::pos2(
            line.right() - buttons_width(ui, &buttons, labels),
            line.top(),
        ),
        line.max,
    );
    let right = if show {
        actions_rect.left() - 4.0
    } else {
        appearance::paint_usage_chips(ui, line, line.right(), face.usage) - 4.0
    };
    let weak = ui.visuals().weak_text_color();
    let caption = appearance::FONT_CAPTION;
    let lead_in = match face.state {
        Some(AgentState::WaitingPermission) => Some("Approve: "),
        Some(AgentState::WaitingInput) => Some("Waiting on: "),
        _ => None,
    };
    let galley = match lead_in {
        Some(prefix) => one_line(
            ui,
            &[
                (prefix, caption, face.glyph.tint),
                (&face.text, caption, weak),
            ],
            right - left,
        ),
        None => one_line(ui, &[(&face.text, caption, weak)], right - left),
    };
    ui.painter().galley(
        egui::pos2(left, line.center().y - galley.size().y * 0.5),
        galley,
        weak,
    );
    attention_actions(
        ui,
        ActionsInput {
            card,
            rect: actions_rect,
            target: face.target,
            session_id: face.session_id,
            buttons,
            show,
            labels,
        },
    )
}

/// The card tooltip: where the session runs, and each folded notice.
fn card_hover(card: egui::Response, face: &CardFace<'_>) -> egui::Response {
    let label = match (face.brand_icon, face.brand_label) {
        (Some(_), Some(label)) => label,
        (Some(_), None) => "Agent",
        _ => "",
    };
    card.on_hover_ui(|ui| {
        ui.set_max_width(360.0);
        if !label.is_empty() {
            ui.weak(label);
        }
        if let Some(session) = face.session {
            ui.weak(crate::remote_ui::location_label(session));
        }
        ui.label(&face.text);
        for extra in face.extra.iter().take(8) {
            ui.label(format!(
                "{}: {}",
                extra.state.label(),
                notice_preview(&extra.summary)
            ));
        }
        if face.extra.len() > 8 {
            ui.weak(format!("…and {} more", face.extra.len().saturating_sub(8)));
        }
    })
}
