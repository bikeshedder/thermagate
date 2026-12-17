use std::fmt::Debug;

use internment::Intern;
use serde::Serialize;

use super::string::MultilingualString;

#[derive(Clone, Debug, Serialize)]
pub struct EnumVariant<T: Clone> {
    pub value: T,
    pub code: Intern<String>,
    pub label: MultilingualString,
    /// What the variant does, in one line
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<MultilingualString>,
    /// A lucide icon name (kebab-case), for the frontend
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Intern<String>>,
}
