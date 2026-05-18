use crate::model::app::ButtonId;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Quit,
    FocusNext,
    FocusPrev,
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    SwapColumnLeft,
    SwapColumnRight,
    OpenTablePicker,
    /// Generic close for any popup (Esc).
    ClosePopup,
    /// Used in TablePicker modal to commit the highlighted entry.
    ConfirmModal,
    SelectTable(String),
    EnterEdit,
    CommitEdit,
    CancelEdit,
    SetEditNull,
    InsertChar(char),
    Backspace,
    Press(ButtonId),
    /// Used by the SavePrompt modal to resolve the queued action.
    ResolveSavePrompt {
        save: bool,
    },
    CreateRow,
    DeleteRow,
    ResolveDeleteConfirm {
        confirm: bool,
    },
    None,
}
