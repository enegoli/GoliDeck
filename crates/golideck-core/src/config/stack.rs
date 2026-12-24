//! Per-stack options of a folder stack: which entries it shows, their order, the columns
//! of the list view and what a click on a subfolder does.

use serde::{Deserialize, Serialize};

use super::item::is_default;
use crate::i18n::tr;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum StackSort {
    #[default]
    Name,
    Modified,
    /// File name extension.
    Kind,
    Size,
}

impl StackSort {
    pub const ALL: [StackSort; 4] = [
        StackSort::Name,
        StackSort::Modified,
        StackSort::Kind,
        StackSort::Size,
    ];
    pub fn label(self) -> &'static str {
        match self {
            StackSort::Name => tr("Name", "名前"),
            StackSort::Modified => tr("Date modified", "更新日時"),
            StackSort::Kind => tr("Type (extension)", "種類（拡張子）"),
            StackSort::Size => tr("Size", "サイズ"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum StackShow {
    #[default]
    All,
    Files,
    Folders,
}

impl StackShow {
    pub const ALL: [StackShow; 3] = [StackShow::All, StackShow::Files, StackShow::Folders];
    pub fn label(self) -> &'static str {
        match self {
            StackShow::All => tr("Files and folders", "すべて"),
            StackShow::Files => tr("Files only", "ファイルのみ"),
            StackShow::Folders => tr("Folders only", "フォルダのみ"),
        }
    }
}

/// The defaults are how folder stacks worked before these options existed, and are not
/// written to the file.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct FolderOptions {
    #[serde(skip_serializing_if = "is_default")]
    pub sort: StackSort,
    #[serde(skip_serializing_if = "is_default")]
    pub descending: bool,
    pub folders_first: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub show: StackShow,
    /// As typed: "PDF, xlsx .png". Empty = every file. Never applies to folders.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub extensions: String,
    /// List view: extra columns.
    #[serde(skip_serializing_if = "is_default")]
    pub show_modified: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub show_size: bool,
    /// A click on a subfolder shows it in the popup instead of opening Explorer.
    #[serde(skip_serializing_if = "is_default")]
    pub navigate: bool,
}

impl FolderOptions {
    /// The part that decides which entries the preview on the dock shows.
    pub fn preview_conditions(&self) -> impl std::fmt::Debug + '_ {
        let order = (self.sort, self.descending, self.folders_first);
        (order, self.show, &self.extensions)
    }
}

impl Default for FolderOptions {
    fn default() -> Self {
        Self {
            sort: StackSort::Name,
            descending: false,
            folders_first: true,
            show: StackShow::All,
            extensions: String::new(),
            show_modified: false,
            show_size: false,
            navigate: false,
        }
    }
}
