use std::{collections::HashMap, io};

use internment::Intern;
use serde::Deserialize;

use crate::model::{r#enum::EnumVariant, string::MultilingualString};

use super::error::CatalogError;

#[derive(Debug, Clone, Deserialize)]
pub struct Row {
    pub name: String,
    pub code: String,
    pub value: u16,
    pub label_en: String,
    pub label_de: String,
    pub description_en: String,
    pub description_de: String,
    pub icon: String,
}

impl Row {
    /// The description, when the row has one in either language
    fn description(&self) -> Option<MultilingualString> {
        if self.description_en.is_empty() && self.description_de.is_empty() {
            return None;
        }
        Some(MultilingualString {
            de: Intern::new(self.description_de.clone()),
            en: Intern::new(self.description_en.clone()),
        })
    }

    fn icon(&self) -> Option<Intern<String>> {
        (!self.icon.is_empty()).then(|| Intern::new(self.icon.clone()))
    }
}

impl From<Row> for EnumVariant<u16> {
    fn from(val: Row) -> Self {
        EnumVariant {
            description: val.description(),
            icon: val.icon(),
            code: val.code.into(),
            value: val.value,
            label: MultilingualString {
                de: Intern::new(val.label_de),
                en: Intern::new(val.label_en),
            },
        }
    }
}

impl TryInto<EnumVariant<u8>> for Row {
    type Error = CatalogError;
    fn try_into(self) -> Result<EnumVariant<u8>, Self::Error> {
        Ok(EnumVariant {
            description: self.description(),
            icon: self.icon(),
            code: self.code.into(),
            value: self
                .value
                .try_into()
                .map_err(|_| CatalogError::InvalidEnum8Value(self.value))?,
            label: MultilingualString {
                de: Intern::new(self.label_de),
                en: Intern::new(self.label_en),
            },
        })
    }
}

#[derive(Default)]
pub struct EnumsCsv {
    pub enums: HashMap<String, Vec<Row>>,
}

pub fn read_enums(reader: impl io::Read) -> Result<EnumsCsv, CatalogError> {
    let mut csv = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(reader);
    let rows = csv.deserialize::<Row>();
    let mut enums_csv = EnumsCsv::default();
    for row_result in rows {
        let row = row_result?;
        enums_csv
            .enums
            .entry(row.name.clone())
            .or_insert_with(Vec::new)
            .push(row);
    }
    Ok(enums_csv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn description_and_icon_are_optional() {
        let csv = "name,value,code,label_en,label_de,description_en,description_de,icon,comment\n\
                   Mode,1,On,On,An,Runs.,Läuft.,power,\n\
                   Mode,2,Off,Off,Aus,,,,\n";
        let mut enums = read_enums(csv.as_bytes()).unwrap();
        let rows = enums.enums.remove("Mode").unwrap();
        let on: EnumVariant<u16> = rows[0].clone().into();
        let off: EnumVariant<u16> = rows[1].clone().into();
        assert_eq!(
            on.description.map(|d| d.de.to_string()),
            Some("Läuft.".into())
        );
        assert_eq!(on.icon.map(|i| i.to_string()), Some("power".into()));
        assert!(off.description.is_none());
        assert!(off.icon.is_none());
    }
}
