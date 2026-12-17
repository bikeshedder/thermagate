use std::io;

use serde::{Deserialize, Deserializer, Serialize, de};

use super::error::CatalogError;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Page {
    pub path: String,
    /// A view of its own in the web UI that computes from the params ("cop")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    #[serde(default = "Vec::new")]
    pub params: Vec<PageParam>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PageParam {
    pub device: String,
    pub param: String,
}

impl<'de> Deserialize<'de> for PageParam {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        let parts: Vec<&str> = s.splitn(2, '.').collect();

        if parts.len() != 2 {
            return Err(de::Error::custom("Invalid format, expected 'device.param'"));
        }

        Ok(PageParam {
            device: parts[0].to_string(),
            param: parts[1].to_string(),
        })
    }
}

/// The device menus: the heat pump's, and one set every external mixer gets
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pages {
    pub heat_pump: Vec<Page>,
    /// Params name the template devices `hc` and `hcm`, which stand for the
    /// mixer's HCn/HCMn (n ≥ 2)
    pub mixer: Vec<Page>,
}

/// The device whose params a mixer template device has: `hc` → HC2,
/// `hcm` → HCM2 (see `selection::mixer_template`)
pub fn template_device(key: &str) -> Option<&'static str> {
    match key {
        "hc" => Some("hc2"),
        "hcm" => Some("hcm2"),
        _ => None,
    }
}

pub fn read_pages(reader: impl io::Read) -> Result<Pages, CatalogError> {
    serde_json::from_reader(reader).map_err(CatalogError::InvalidPagesJson)
}
