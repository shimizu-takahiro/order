use super::{
    ActionId, ActionInput, ActionRoute, AttachmentPolicy, BuiltinDescriptor, ChooserKind,
    SearchMode, Verb,
};
use serde::{Deserialize, Serialize};

macro_rules! builtins {
    ($($id:ident($name:literal) { $($descriptor:tt)* })+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
        #[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
        pub enum BuiltinId {
            $(#[serde(rename = $name)] $id,)+
        }

        impl BuiltinId {
            pub const ALL: &'static [Self] = &[$(Self::$id,)+];

            pub fn name(self) -> &'static str {
                match self { $(Self::$id => $name,)+ }
            }

            /// Built-ins with fixed aliases own their name. The others yield
            /// their name to a user command with the same name and keep only
            /// a preferred alias when it is free.
            pub fn reserves_name(self) -> bool {
                !self.descriptor().aliases.is_empty()
            }

            pub(super) fn descriptor(self) -> BuiltinDescriptor {
                match self { $(Self::$id => BuiltinDescriptor { $($descriptor)* },)+ }
            }
        }

        #[allow(non_upper_case_globals)]
        impl ActionId {
            $(pub const $id: Self = Self::Builtin(BuiltinId::$id);)+
            pub const ALL: [Self; BuiltinId::ALL.len()] = [$(Self::$id,)+];
        }
    };
}

const SAVE_AND_OPEN: Option<(Verb, &str)> = Some((Verb::SaveAndOpen, "Save and open note"));
pub(super) const CONTINUE_LATEST: (Verb, &str) =
    (Verb::ContinueLatest, "Continue last conversation");

builtins! {
    Todo("todo") {
        title: "Todo",
        description: "Add a task to today's note",
        placeholder: "What needs doing?",
        route: ActionRoute::Submit,
        input: ActionInput::Content,
        attachments: AttachmentPolicy::Any,
        fallback: Some("Todo"),
        primary: (Verb::AddTask, "Add task"),
        secondary: SAVE_AND_OPEN,
        aliases: &["todo", "t"],
        preferred_alias: None,
        extra_alias: None,
        keywords: &["task", "notes", "capture"],
    }
    Done("done") {
        title: "Done",
        description: "Mark work as complete",
        placeholder: "Find a task or log completed work…",
        route: ActionRoute::Submit,
        input: ActionInput::Tasks,
        attachments: AttachmentPolicy::Any,
        fallback: Some("Done"),
        primary: (Verb::LogDone, "Log completion"),
        secondary: SAVE_AND_OPEN,
        aliases: &["done", "d"],
        preferred_alias: None,
        extra_alias: None,
        keywords: &["complete", "finish", "task"],
    }
    Note("note") {
        title: "Note",
        description: "Capture Markdown and attachments in today's note",
        placeholder: "Write a note or attach a file…",
        route: ActionRoute::Submit,
        input: ActionInput::Content,
        attachments: AttachmentPolicy::Any,
        fallback: None,
        primary: (Verb::SaveNote, "Save note"),
        secondary: SAVE_AND_OPEN,
        aliases: &[],
        preferred_alias: Some("note"),
        extra_alias: Some("n"),
        keywords: &["markdown", "notes", "capture", "journal"],
    }
    Ask("ask") {
        title: "Ask",
        description: "Ask",
        placeholder: "What would you like to ask?",
        route: ActionRoute::Submit,
        input: ActionInput::Content,
        attachments: AttachmentPolicy::Any,
        fallback: Some("Ask"),
        primary: (Verb::Ask, "Ask"),
        secondary: Some(CONTINUE_LATEST),
        aliases: &["ask", "a"],
        preferred_alias: Some("chat"),
        extra_alias: None,
        keywords: &["question", "chat", "ai"],
    }
    Workspace("workspace") {
        title: "Workspace",
        description: "Switch the agent's working directory",
        placeholder: "Find workspace…",
        route: ActionRoute::Chooser { chooser: ChooserKind::Workspace },
        input: ActionInput::Picker,
        attachments: AttachmentPolicy::None,
        fallback: None,
        primary: (Verb::Workspace, "Choose workspace"),
        secondary: None,
        aliases: &["workspace", "ws"],
        preferred_alias: Some("switch"),
        extra_alias: None,
        keywords: &["folder", "switch", "project"],
    }
    History("history") {
        title: "History",
        description: "Open a previous conversation",
        placeholder: "Find conversation…",
        route: ActionRoute::Chooser { chooser: ChooserKind::History },
        input: ActionInput::Picker,
        attachments: AttachmentPolicy::None,
        fallback: None,
        primary: (Verb::History, "Open conversation"),
        secondary: None,
        aliases: &["history"],
        preferred_alias: None,
        extra_alias: None,
        keywords: &["threads", "past", "chat"],
    }
    Show("show") {
        title: "Show",
        description: "Open the workspace in File Explorer",
        placeholder: "Open the active workspace in File Explorer",
        route: ActionRoute::Submit,
        input: ActionInput::None,
        attachments: AttachmentPolicy::None,
        fallback: None,
        primary: (Verb::Show, "Show workspace"),
        secondary: None,
        aliases: &[],
        preferred_alias: Some("show"),
        extra_alias: None,
        keywords: &["explorer", "folder", "reveal"],
    }
    Code("code") {
        title: "Code",
        description: "Open the workspace in Visual Studio Code",
        placeholder: "Open the active workspace in Visual Studio Code",
        route: ActionRoute::Submit,
        input: ActionInput::None,
        attachments: AttachmentPolicy::None,
        fallback: None,
        primary: (Verb::Code, "Open in VS Code"),
        secondary: None,
        aliases: &[],
        preferred_alias: Some("code"),
        extra_alias: None,
        keywords: &["vscode", "editor", "project"],
    }
    Open("open") {
        title: "Open",
        description: "Open a web URL or local document",
        placeholder: "Web URL or workspace file path…",
        route: ActionRoute::Submit,
        input: ActionInput::Open,
        attachments: AttachmentPolicy::OneFile,
        fallback: None,
        primary: (Verb::Open, "Review target"),
        secondary: None,
        aliases: &[],
        preferred_alias: Some("open"),
        extra_alias: None,
        keywords: &["web", "url", "document", "file"],
    }
    Calc("calc") {
        title: "Calc",
        description: "Preview an arithmetic result",
        placeholder: "Enter an expression…",
        route: ActionRoute::Calculator,
        input: ActionInput::Calculation,
        attachments: AttachmentPolicy::None,
        fallback: None,
        primary: (Verb::CopyResult, "Copy result"),
        secondary: None,
        aliases: &[],
        preferred_alias: Some("calc"),
        extra_alias: None,
        keywords: &["calculate", "arithmetic", "math"],
    }
    Find("find") {
        title: "Find",
        description: "Find files by name in the workspace",
        placeholder: "Search file names…",
        route: ActionRoute::Search { mode: SearchMode::Find },
        input: ActionInput::Search,
        attachments: AttachmentPolicy::None,
        fallback: None,
        primary: (Verb::Find, "Find files"),
        secondary: None,
        aliases: &[],
        preferred_alias: Some("find"),
        extra_alias: None,
        keywords: &["search", "name", "file"],
    }
    Grep("grep") {
        title: "Grep",
        description: "Search text in workspace files",
        placeholder: "Search file contents…",
        route: ActionRoute::Search { mode: SearchMode::Grep },
        input: ActionInput::Search,
        attachments: AttachmentPolicy::None,
        fallback: None,
        primary: (Verb::Grep, "Search file contents"),
        secondary: None,
        aliases: &[],
        preferred_alias: Some("grep"),
        extra_alias: None,
        keywords: &["search", "text", "contents"],
    }
    Exec("exec") {
        title: "Exec",
        description: "Open a registered app",
        placeholder: "Find a registered app…",
        route: ActionRoute::Chooser { chooser: ChooserKind::Exec },
        input: ActionInput::Picker,
        attachments: AttachmentPolicy::None,
        fallback: None,
        primary: (Verb::Exec, "Choose app"),
        secondary: None,
        aliases: &[],
        preferred_alias: Some("exec"),
        extra_alias: None,
        keywords: &["app", "application", "launch"],
    }
}
