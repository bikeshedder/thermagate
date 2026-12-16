use std::fmt;

use internment::Intern;
use rust_decimal::Decimal;
use serde::Serialize;

use crate::{
    can::device::Device,
    model::{
        r#enum::EnumVariant, string::MultilingualString, time::Time, time_range::TimeRange,
        unit::Unit,
    },
};

#[derive(Debug, Serialize)]
pub struct Param {
    pub id: u16,
    pub name: Intern<String>,
    pub label: MultilingualString,
    pub read: bool,
    pub write: bool,
    pub r#type: ParamType,
    /// The menu of the RoCon it is in, e.g. `Information :: Values`
    #[serde(skip)]
    pub menu_title: String,
    /// The built-in device that has it (HG1, HC1, Outdoor)
    #[serde(skip)]
    pub device: Option<Device>,
    /// HC2 or HCM2 if every external mixer has it
    #[serde(skip)]
    pub mixer_device: Option<Device>,
}

impl Param {
    pub fn unit(&self) -> Option<Unit> {
        match &self.r#type {
            ParamType::I8(p) => p.unit,
            ParamType::I16(p) => p.unit,
            ParamType::U16(p) => p.unit,
            ParamType::Dec(p) => p.unit,
            _ => None,
        }
    }
}

impl fmt::Display for Param {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)
    }
}

#[derive(Debug, Serialize)]
pub enum ParamType {
    Bool(BoolParam),
    I8(I8Param),
    I16(I16Param),
    U16(U16Param),
    Dec(DecParam),
    Enum8(EnumParam<u8>),
    Enum16(EnumParam<u16>),
    Time(TimeParam),
    TimeRange(TimeRangeParam),
}

#[derive(Debug, Serialize)]
pub struct BoolParam {
    pub default: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct I8Param {
    pub default: Option<i8>,
    pub unit: Option<Unit>,
    pub min: Option<i8>,
    pub max: Option<i8>,
    /// The steps a value goes in (from `min`)
    pub step: Option<i8>,
}

#[derive(Debug, Serialize)]
pub struct I16Param {
    pub default: Option<i16>,
    pub unit: Option<Unit>,
    pub min: Option<i16>,
    pub max: Option<i16>,
    /// The steps a value goes in (from `min`)
    pub step: Option<i16>,
}

#[derive(Debug, Serialize)]
pub struct U16Param {
    pub default: Option<u16>,
    pub unit: Option<Unit>,
    pub min: Option<u16>,
    pub max: Option<u16>,
    /// The steps a value goes in (from `min`)
    pub step: Option<u16>,
}

#[derive(Debug, Serialize)]
pub struct DecParam {
    pub default: Option<Decimal>,
    pub unit: Option<Unit>,
    pub scale: u32,
    pub min: Option<Decimal>,
    pub max: Option<Decimal>,
    /// The steps a value goes in (from `min`), e.g. 0.5
    pub step: Option<Decimal>,
}

#[derive(Debug, Serialize)]
pub struct EnumParam<T: Clone> {
    pub default: Option<EnumVariant<T>>,
    pub variants: Vec<EnumVariant<T>>,
}

#[derive(Debug, Serialize)]
pub struct TimeParam {
    pub default: Option<Time>,
}

#[derive(Debug, Serialize)]
pub struct TimeRangeParam {
    pub default: Option<TimeRange>,
}
