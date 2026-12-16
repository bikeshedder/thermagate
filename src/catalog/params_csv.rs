use std::io;

use itertools::Itertools;
use num_traits::Num;
use serde::{Deserialize, Deserializer, de};

use crate::{
    can::device::Device,
    catalog::param::{EnumParam, I8Param, I16Param, TimeParam, TimeRangeParam, U16Param},
    model::{
        r#enum::EnumVariant, string::MultilingualString, time::Time, time_range::TimeRange,
        unit::Unit,
    },
};

use super::{
    enums_csv::EnumsCsv,
    error::CatalogError,
    param::{BoolParam, DecParam, Param, ParamType},
};

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum TypeName {
    Bool,
    I8,
    I16,
    U16,
    Dec,
    Enum8,
    Enum16,
    TimeRange,
    Time,
}

#[derive(Debug, serde::Deserialize)]
struct ParamRow {
    id: String,
    name: String,
    menu_title: String,
    label_en: String,
    label_de: String,
    r#type: TypeName,
    unit: Option<Unit>,
    scale: Option<u32>,
    device: Option<Device>,
    mixer_device: Option<Device>,
    values: String,
    increment: String,
    default: String,
    #[serde(deserialize_with = "deserialize_bool")]
    read: bool,
    #[serde(deserialize_with = "deserialize_bool")]
    write: bool,
}

pub fn read_params(reader: impl io::Read, enums: EnumsCsv) -> Result<Vec<Param>, CatalogError> {
    let mut csv = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(reader);
    let mut params = Vec::new();
    for result in csv.deserialize::<ParamRow>() {
        let row = result?;
        let param = Param {
            // FIXME proper error handling
            id: parse_id(&row.id),
            name: row.name.into(),
            label: MultilingualString {
                de: row.label_de.into(),
                en: row.label_en.into(),
            },
            r#type: type_from_parts(
                row.r#type,
                row.unit,
                row.scale,
                row.values.as_str(),
                row.increment.as_str(),
                row.default.as_str(),
                &enums,
            )?,
            read: row.read,
            write: row.write,
            menu_title: row.menu_title,
            device: row.device,
            mixer_device: row.mixer_device,
        };
        params.push(param)
    }
    Ok(params)
}

fn type_from_parts(
    r#type: TypeName,
    unit: Option<Unit>,
    scale: Option<u32>,
    values: &str,
    increment: &str,
    default: &str,
    enums: &EnumsCsv,
) -> Result<ParamType, CatalogError> {
    Ok(match r#type {
        TypeName::Bool => ParamType::Bool(BoolParam {
            default: parse_bool(default),
        }),
        TypeName::Dec => {
            let (min, max) = parse_range(values);
            ParamType::Dec(DecParam {
                unit,
                scale: scale
                    .map(|s| match s {
                        1000 => 3,
                        100 => 2,
                        10 => 1,
                        _ => panic!("Unsupported scale: {s}"),
                    })
                    .unwrap_or_default(),
                min,
                max,
                step: parse_opt_num(increment),
                default: parse_opt_num(default),
            })
        }
        TypeName::I8 => {
            assert_eq!(scale, None);
            let (min, max) = parse_range(values);
            ParamType::I8(I8Param {
                unit,
                min,
                max,
                step: parse_opt_num(increment),
                default: parse_opt_num(default),
            })
        }
        TypeName::I16 => {
            assert_eq!(scale, None);
            let (min, max) = parse_range(values);
            ParamType::I16(I16Param {
                unit,
                min,
                max,
                step: parse_opt_num(increment),
                default: parse_opt_num(default),
            })
        }
        TypeName::U16 => {
            assert_eq!(scale, None);
            let (min, max) = parse_range(values);
            ParamType::U16(U16Param {
                unit,
                min,
                max,
                step: parse_opt_num(increment),
                default: parse_opt_num(default),
            })
        }
        TypeName::Enum8 => {
            assert_eq!(scale, None);
            assert_eq!(unit, None);
            let variants: Vec<EnumVariant<u8>> = enums
                .enums
                .get(values)
                .ok_or_else(|| CatalogError::UnknownEnum(values.to_owned()))?
                .iter()
                .map(|v| v.clone().try_into())
                .try_collect()?;
            ParamType::Enum8(EnumParam::<u8> {
                default: get_default_enum_value(&variants, default)?,
                variants,
            })
        }
        TypeName::Enum16 => {
            assert_eq!(scale, None);
            assert_eq!(unit, None);
            let variants = enums
                .enums
                .get(values)
                .ok_or_else(|| CatalogError::UnknownEnum(values.to_owned()))?
                .iter()
                .map(|v| v.clone().into())
                .collect::<Vec<_>>();
            ParamType::Enum16(EnumParam {
                default: get_default_enum_value(&variants, default)?,
                variants,
            })
        }
        TypeName::TimeRange => {
            assert_eq!(unit, None);
            assert_eq!(values, "");
            ParamType::TimeRange(TimeRangeParam {
                default: parse_time_range_default(default)?,
            })
        }
        TypeName::Time => {
            assert_eq!(unit, None);
            assert_eq!(values, "");
            ParamType::Time(TimeParam {
                default: parse_time_default(default)?,
            })
        }
    })
}

fn parse_id(s: &str) -> u16 {
    assert!(s.starts_with("0x"));
    u16::from_str_radix(&s[2..], 16).unwrap()
}

/// A time of day as the CSV writes it ("06:30"); empty is none
fn parse_time_default(s: &str) -> Result<Option<Time>, CatalogError> {
    if s.is_empty() {
        return Ok(None);
    }
    parse_time(s).map(Some)
}

/// A time range as the CSV writes it ("06:00-22:00"); empty is none
fn parse_time_range_default(s: &str) -> Result<Option<TimeRange>, CatalogError> {
    if s.is_empty() {
        return Ok(None);
    }
    let invalid = || CatalogError::InvalidTimeDefault(s.to_owned());
    let (start, end) = s.split_once('-').ok_or_else(invalid)?;
    Ok(Some(TimeRange {
        start: parse_time(start)?,
        end: parse_time(end)?,
    }))
}

fn parse_time(s: &str) -> Result<Time, CatalogError> {
    let invalid = || CatalogError::InvalidTimeDefault(s.to_owned());
    let (hour, minute) = s.trim().split_once(':').ok_or_else(invalid)?;
    let hour = hour.parse().map_err(|_| invalid())?;
    let minute = minute.parse().map_err(|_| invalid())?;
    Time::new(hour, minute).ok_or_else(invalid)
}

fn parse_opt_num<T: Num>(s: &str) -> Option<T> {
    if s.is_empty() {
        None
    } else {
        Some(parse_num(s))
    }
}

fn parse_num<T: Num>(s: &str) -> T {
    if let Ok(v) = T::from_str_radix(s, 10) {
        v
    } else {
        panic!("Invalid value: {s}");
    }
}

fn parse_range<T: Num>(s: &str) -> (Option<T>, Option<T>) {
    if s.is_empty() {
        return (None, None);
    }
    if let Some((min, max)) = s.rsplit_once("-") {
        (Some(parse_num(min.trim())), Some(parse_num(max.trim())))
    } else {
        panic!("Invalid range: {s}")
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s {
        "TRUE" | "true" | "1" => Some(true),
        "FALSE" | "false " | "0" => Some(false),
        _ => None,
    }
}

fn deserialize_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let buf = String::deserialize(deserializer)?;
    match buf.as_ref() {
        "TRUE" | "true" | "1" => Ok(true),
        "FALSE" | "false " | "0" => Ok(false),
        other => Err(de::Error::invalid_value(
            de::Unexpected::Str(other),
            &"TRUE or FALSE",
        )),
    }
}

fn get_default_enum_value<T: Clone>(
    variants: &[EnumVariant<T>],
    code: &str,
) -> Result<Option<EnumVariant<T>>, CatalogError> {
    if code.is_empty() {
        return Ok(None);
    }
    variants
        .iter()
        .find(|v| *v.code == code)
        .ok_or_else(|| CatalogError::UnknownEnumVariant(code.to_owned()))
        .map(|v| Some(v.clone()))
}

#[cfg(test)]
mod tests {
    use crate::can::param::CanParam;
    use crate::catalog::Catalog;
    use crate::model::value::Value;

    #[test]
    fn test_enum8_decode() {
        let catalog = Catalog::load().unwrap();
        let param = catalog.param_by_name("operating_mode").unwrap();
        assert_eq!(
            param.decode([1, 0]),
            Some(Value::Enum8(1, Some(String::from("Standby").into()))),
        );
        assert_eq!(
            param.decode([11, 0]),
            Some(Value::Enum8(11, Some(String::from("Auto1").into()))),
        );
        assert_eq!(param.decode([99, 0]), Some(Value::Enum8(99, None)),);
    }

    #[test]
    fn test_enum16_decode() {
        let catalog = Catalog::load().unwrap();
        let param = catalog.param_by_name("mode").unwrap();
        assert_eq!(
            param.decode([0, 0]),
            Some(Value::Enum16(0, Some(String::from("NoRequest").into()))),
        );
        assert_eq!(
            param.decode([0, 1]),
            Some(Value::Enum16(1, Some(String::from("Heating").into()))),
        );
        assert_eq!(param.decode([0, 99]), Some(Value::Enum16(99, None)),);
    }

    #[test]
    fn test_u16_decode() {
        let catalog = Catalog::load().unwrap();
        let param = catalog.param_by_name("energy_hot_water").unwrap();
        assert_eq!(param.decode([0x77, 0x09]), Some(Value::U16(30473)));
        assert_eq!(param.decode([0x80, 0x01]), Some(Value::U16(32769)));
        assert_eq!(param.decode([0xff, 0xff]), Some(Value::U16(65535)));
        // 0x8000 is used by the heat pump to signal a missing value
        assert_eq!(param.decode([0x80, 0x00]), None);
    }

    #[test]
    fn time_defaults() {
        use crate::catalog::param::ParamType;
        use crate::model::{time::Time, time_range::TimeRange};

        let catalog = Catalog::load().unwrap();
        let range = |name: &str| match &catalog.param_by_name(name).unwrap().r#type {
            ParamType::TimeRange(p) => p.default.clone(),
            _ => panic!("{name} is no time range"),
        };
        assert_eq!(
            range("hc_auto_1_mon_1"),
            Some(TimeRange {
                start: Time::new_const(6, 0),
                end: Time::new_const(22, 0),
            }),
        );
        // the factory's "unused" cycle
        assert_eq!(
            range("hc_auto_1_mon_2"),
            Some(TimeRange {
                start: Time::new_const(0, 0),
                end: Time::new_const(0, 0),
            }),
        );
        assert_eq!(range("hc_auto_1_mon_fri_1"), None);
        match &catalog
            .param_by_name("anti_legionella_time")
            .unwrap()
            .r#type
        {
            ParamType::Time(p) => assert_eq!(p.default, Some(Time::new_const(3, 30))),
            _ => panic!("anti_legionella_time is no time"),
        }
    }
}
