use super::super::doc::Buffer;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Visual,
    VisualLine,
    VisualBlock,
    Command,
}

impl Mode {
    /// Any selection mode (charwise, linewise, or block).
    #[must_use]
    pub fn is_visual(self) -> bool {
        matches!(self, Mode::Visual | Mode::VisualLine | Mode::VisualBlock)
    }
}

/// UI-toolkit-neutral key. The egui adapter maps `Key`/`Event` to this.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Enter,
    Backspace,
    Delete,
    Escape,
    Tab,
    BackTab,
    /// Visual-block toggle. The view routes Ctrl-V here in vim
    /// Normal/Visual modes (where vim owns it, IdeaVim-style) and keeps
    /// it as paste everywhere else, so modeless editing never loses paste.
    CtrlV,
    /// Ctrl-^ (Ctrl-6): edit the alternate file.
    CtrlCaret,
    /// Any other Ctrl chord vim owns in its current mode, as the lowercase
    /// letter (`Ctrl('r')` is redo in Normal mode).
    Ctrl(char),
}

/// Ctrl-W pane moves; the GUI owns the layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneMove {
    Left,
    Right,
    Up,
    Down,
    /// `Ctrl-W w`: the next pane, wrapping.
    Next,
}

/// Where `:sp file`, `:vs file` and `:tabe file` open their file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitPlace {
    Below,
    Beside,
    NewTab,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// `:wa`: save every modified native buffer.
    SaveAll,
    /// `:bn` / `:bp`: the next or previous tab of the focused pane.
    CycleTab {
        forward: bool,
    },
    /// `:ls`, `:buffers`, `:b`: the Recent Files list.
    RecentFiles,
    /// `:sp file`, `:vs file`, `:tabe file`: open another file there.
    SplitFile {
        path: String,
        place: SplitPlace,
    },
    /// A vim message for the editor's message row (`E492: …`).
    Message(String),
    /// Ctrl-W h/j/k/l/w: focus another pane.
    FocusPane(PaneMove),
    Bell,
    Save,
    SaveForce,
    Quit,
    QuitForce,
    /// Save, then close once the write settles (`:wq`, `:x`).
    WriteQuit {
        force: bool,
    },
    /// Save every buffer, then close every native editor tab (`:wqa`).
    WriteQuitAll {
        force: bool,
    },
    /// Close every native editor tab (`:qa`); dirty tabs block unless forced.
    QuitAll {
        force: bool,
    },
    /// Open the workspace split below (`:split`); the GUI owns layout.
    Split,
    /// Open the workspace split beside (`:vsplit`); the GUI owns layout.
    Vsplit,
    /// Open a new workspace tab (`:tabnew`); the GUI owns layout.
    TabNew,
    /// Open the existing application file picker.
    OpenFilePicker,
    /// Show Quick Documentation for the cursor (`K` in Normal, Cmd/Ctrl+K,
    /// F1, Ctrl+J); the GUI owns servers and popups.
    Hover,
    /// Jump to the definition under the cursor (`gd`, F12); the GUI
    /// owns servers and opening the target.
    GotoDefinition,
    /// Open the file named under the cursor (`gf`). The text may end in
    /// `:line[:col]`; the GUI resolves it against the file and project.
    GotoFile(String),
    /// Edit the alternate (previously active) file (Ctrl-^ / Ctrl-6,
    /// `:e#`).
    AlternateFile,
    /// Ctrl-O past the oldest jump of this buffer: go Back in the GUI's
    /// cross-file navigation history.
    JumpBack,
    /// Ctrl-I past the newest jump of this buffer: go Forward.
    JumpForward,
    /// `:e path`: like [`Effect::GotoFile`], but a missing file opens as
    /// a new buffer that the first write creates.
    EditFile(String),
    /// `:e` reloads the file from disk; with `force` (`:e!`) unsaved
    /// changes are dropped, without it a dirty buffer refuses.
    Reload {
        force: bool,
    },
    /// Jump to the implementations of the symbol under the cursor
    /// (Cmd/Ctrl+Alt+B); several open the chooser.
    GotoImplementation,
    /// Jump to the type of the symbol under the cursor (Cmd/Ctrl+Shift+B).
    GotoTypeDefinition,
    /// Open Find in Files (Cmd/Ctrl+Shift+F), seeded from a one-line
    /// selection; the GUI owns the project search.
    FindInFiles,
    /// Open Replace in Files (Cmd/Ctrl+Shift+R), seeded like
    /// [`Effect::FindInFiles`].
    ReplaceInFiles,
    /// List references for the symbol under the cursor. The GUI owns
    /// language servers and the results window.
    FindReferences,
    /// Open the call hierarchy (`types: false`, Ctrl+Alt+H) or the type
    /// hierarchy (`types: true`) of the symbol under the cursor.
    Hierarchy {
        types: bool,
    },
    /// Preview and apply a language-server symbol rename after review.
    RenameSymbol,
    /// Open the GUI find bar (modeless Cmd/Ctrl+F; `replace` for
    /// Cmd/Ctrl+R/H). Vim keeps its own `/` and `:s` prompts.
    FindBar {
        replace: bool,
    },
    /// Ask the language server for completions at the caret (Ctrl+Space).
    Complete,
    /// Reformat the document through the language server (Cmd/Ctrl+Alt+L).
    Format,
    /// Show code actions / quick fixes at the caret or selection (Alt+Enter).
    CodeActions,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
}

pub trait ModalEngine {
    fn mode(&self) -> Mode;
    fn cursor(&self) -> Cursor;
    /// Ordered (anchor, cursor) ends while selecting.
    fn selection(&self) -> Option<(Cursor, Cursor)>;
    fn command_line(&self) -> &str;
    fn press_key<B: Buffer>(&mut self, doc: &mut B, key: Key) -> Vec<Effect>;
    fn type_text<B: Buffer>(&mut self, doc: &mut B, text: &str) -> Vec<Effect>;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PendingOp {
    Delete,
    Change,
    Yank,
    /// `>`: shift lines right.
    Indent,
    /// `<`: shift lines left.
    Outdent,
    /// `gu`.
    Lower,
    /// `gU`.
    Upper,
    /// `g~`.
    Toggle,
}

impl PendingOp {
    /// The key recorded for this operator (`g`-operators use their
    /// second key).
    pub(crate) fn letter(self) -> char {
        match self {
            PendingOp::Delete => 'd',
            PendingOp::Change => 'c',
            PendingOp::Yank => 'y',
            PendingOp::Indent => '>',
            PendingOp::Outdent => '<',
            PendingOp::Lower => 'u',
            PendingOp::Upper => 'U',
            PendingOp::Toggle => '~',
        }
    }
}

/// One input as the engine received it: a discrete key, or typed text
/// (Insert mode). Replays (`.`, macros, mappings) feed these back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Key(Key),
    Text(String),
}

/// A command waiting for one more key (the char after `f`, `r`, `m`, …).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Prefix {
    /// `f`, `t`, `F` or `T`.
    Find(char),
    /// `r`: replace with the next char.
    Replace,
    /// `m`: set a mark.
    Mark,
    /// `'` (line) or `` ` `` (exact): jump to a mark.
    Jump { exact: bool },
    /// `q`: start recording a macro.
    Record,
    /// `@`: run a macro.
    Play,
    /// `"`: select a register.
    Register,
    /// `i`/`a` after an operator or in Visual: a text object.
    Object { inner: bool },
    /// `z`: scroll commands.
    Z,
    /// `g`: the `g` commands (`gg`, `gu`, `gv`, …); counts may follow.
    G,
    /// Ctrl-W: window (pane) commands.
    Window,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Register {
    pub(super) text: String,
    pub(super) linewise: bool,
    /// Set by blockwise yank: column count of the yanked rectangle, so a
    /// later `p` pastes a block instead of sequential lines.
    pub(super) block_width: Option<usize>,
}

/// One recorded input bit for `.` repeat: the change replays by parsing
/// these, never by re-reading the buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Bit {
    Key(Key),
    /// Pending operator (`d`, `c`, `y`).
    Op(char),
    /// Motion completing an operator (`w`, `$`, `G`, `g` for `gg`, …).
    Motion(char),
    /// Text typed (or Enter as `"\n"`) during an insert session.
    Type(String),
}

/// A buffer-mutating change, replayed by `.` at the current cursor.
/// Charwise visual changes are not repeatable yet and clear this (Bell).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Repeat {
    Insert {
        text: String,
        place: Place,
    },
    DeleteChars {
        count: usize,
    },
    DeleteMotion {
        motion: char,
        count: usize,
    },
    DeleteLines {
        count: usize,
    },
    /// Blockwise delete replays from rectangle dims (motions cannot
    /// reconstruct ragged columns): `right` is the inclusive max corner.
    BlockDelete {
        height: usize,
        left: usize,
        right: usize,
    },
    ChangeMotion {
        motion: char,
        count: usize,
        text: String,
    },
    ChangeLines {
        count: usize,
        text: String,
    },
    BlockInsert {
        text: String,
        height: usize,
        left: usize,
        append: bool,
    },
    BlockChange {
        text: String,
        height: usize,
        left: usize,
        right: usize,
        append: bool,
    },
    Paste {
        count: usize,
        /// `P`: before the cursor (or above the line).
        before: bool,
    },
    /// Any other change, replayed key by key (text objects, `r`, `~`,
    /// `J`, `>>`, `gu`, …), exactly as vim's `.` does.
    Keys(Vec<Input>),
}

/// Where an insert session parks the cursor before typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    AtCursor,
    AfterCursor,
    LineEnd,
    FirstBlank,
    LineBelow,
    LineAbove,
}

/// Live visual-block insert (`I`/`A`/`c`): typed text replays on the
/// remaining lines when the session ends. `right` is the inclusive max
/// corner column (append inserts just past it per row); `skip_first`
/// leaves the top row alone — it holds the live session's typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BlockPending {
    pub(super) top: usize,
    pub(super) bottom: usize,
    pub(super) left: usize,
    pub(super) right: usize,
    pub(super) append: bool,
    pub(super) skip_first: bool,
}
