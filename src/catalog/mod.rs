//! This module is responsible for loading the csv files containing the
//! all sorts of things which are loaded at application startup but never
//! change. e.g. parameters, enums, pages, etc.

use std::str::FromStr;

use enums_csv::read_enums;
use error::CatalogError;
use pages::{Pages, read_pages, template_device};
use param::Param;
use params_csv::read_params;
use rust_embed::Embed;

use crate::can::device::Device;

pub mod enums_csv;
pub mod error;
pub mod pages;
pub mod param;
pub mod params_csv;

#[derive(Embed)]
#[folder = "data"]
pub struct Data;

pub struct Catalog {
    pub params: Vec<Param>,
    pub pages: Pages,
}

impl Catalog {
    pub fn load() -> Result<Self, CatalogError> {
        // FIXME add support for loading catalog from disk
        let enums = read_enums(
            &*Data::get("enums.csv")
                .expect("File not found data/enums.csv")
                .data,
        )?;
        let params = read_params(
            &*Data::get("params.csv")
                .expect("File not found: data/params.csv")
                .data,
            enums,
        )?;
        let pages = read_pages(
            &*Data::get("pages.json")
                .expect("File not found: data/pages.json")
                .data,
        )?;
        // TODO improve error handling and reporting
        let catalog = Self { params, pages };
        catalog.check_pages()?;
        Ok(catalog)
    }
    /// Every page param names a known device and param; the mixer's pages
    /// may name the template devices `hc` and `hcm` besides real ones
    fn check_pages(&self) -> Result<(), CatalogError> {
        let heat_pump = self.pages.heat_pump.iter().map(|page| (page, false));
        let mixer = self.pages.mixer.iter().map(|page| (page, true));
        for (page, is_mixer) in heat_pump.chain(mixer) {
            for param in &page.params {
                let device = match is_mixer.then(|| template_device(&param.device)).flatten() {
                    Some(template) => template,
                    None => param.device.as_str(),
                };
                Device::from_str(device)
                    .map_err(|_| CatalogError::UnknownDevice(param.device.clone()))?;
                self.param_by_name(&param.param)
                    .ok_or_else(|| CatalogError::UnknownParameter(param.param.clone()))?;
            }
        }
        Ok(())
    }
    pub fn param_by_id(&self, id: u16) -> Option<&Param> {
        // TODO replace this by a HashMap lookup
        self.params.iter().find(|p| p.id == id)
    }
    pub fn param_by_name(&self, name: &str) -> Option<&Param> {
        // TODO replace this by a HashMap lookup
        self.params.iter().find(|p| *p.name == name)
    }
}

#[cfg(test)]
mod page_tests {
    use super::*;

    fn with_mixer_param(param: &str) -> Result<(), CatalogError> {
        let mut catalog = Catalog::load().unwrap();
        catalog.pages.mixer = read_pages(
            format!(r#"{{"heatPump": [], "mixer": [{{"path": "", "params": ["{param}"]}}]}}"#)
                .as_bytes(),
        )
        .unwrap()
        .mixer;
        catalog.check_pages()
    }

    #[test]
    fn mixer_pages_use_template_devices() {
        let catalog = Catalog::load().unwrap();
        assert!(!catalog.pages.mixer.is_empty());
        assert!(with_mixer_param("hc.operating_mode").is_ok());
        assert!(with_mixer_param("hcm.feed_temp_hc_current").is_ok());
        assert!(matches!(
            with_mixer_param("hx.operating_mode"),
            Err(CatalogError::UnknownDevice(_))
        ));
        assert!(matches!(
            with_mixer_param("hc.no_such_param"),
            Err(CatalogError::UnknownParameter(_))
        ));
    }
}
