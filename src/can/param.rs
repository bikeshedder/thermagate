use std::str::FromStr;

use rust_decimal::Decimal;

use crate::{
    catalog::param::{
        BoolParam, DecParam, EnumParam, I8Param, I16Param, Param, ParamType, TimeParam,
        TimeRangeParam, U16Param,
    },
    model::{time::Time, time_range::TimeRange, value::Value},
};

/// Why a value can't be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError {
    #[error("not a valid value")]
    Invalid,
    #[error("outside the allowed range")]
    OutOfRange,
    #[error("finer than the param's steps")]
    NotAStep,
    #[error("not one of the options")]
    UnknownOption,
}

pub trait AsCanParam {
    fn as_can_param(&self) -> &dyn CanParam;
}

pub trait CanParam {
    fn decode(&self, data: [u8; 2]) -> Option<Value>;
    /// The data of a value given as text, as MQTT and the web UI send it:
    /// `true`, `21`, `21.5`, an enum's code, `06:15`, `06:00-22:00` (empty: no
    /// time range).
    fn encode(&self, value: &str) -> Result<[u8; 2], EncodeError>;
}

impl AsCanParam for Param {
    fn as_can_param(&self) -> &dyn CanParam {
        match &self.r#type {
            ParamType::Bool(x) => x,
            ParamType::I8(x) => x,
            ParamType::I16(x) => x,
            ParamType::U16(x) => x,
            ParamType::Dec(x) => x,
            ParamType::Enum8(x) => x,
            ParamType::Enum16(x) => x,
            ParamType::Time(x) => x,
            ParamType::TimeRange(x) => x,
        }
    }
}

impl CanParam for Param {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        self.as_can_param().decode(data)
    }
    fn encode(&self, value: &str) -> Result<[u8; 2], EncodeError> {
        self.as_can_param().encode(value)
    }
}

/// `value` if it lies within `min` and `max` (where given)
fn in_range<T: PartialOrd>(value: T, min: Option<T>, max: Option<T>) -> Result<T, EncodeError> {
    if min.is_some_and(|min| value < min) || max.is_some_and(|max| value > max) {
        Err(EncodeError::OutOfRange)
    } else {
        Ok(value)
    }
}

/// `value` if it is a whole number of `step`s from `min` (or 0)
fn on_step<T>(value: T, min: Option<T>, step: Option<T>) -> Result<T, EncodeError>
where
    T: Copy + Default + PartialEq + std::ops::Sub<Output = T> + std::ops::Rem<Output = T>,
{
    match step {
        Some(step) if step != T::default() => {
            if (value - min.unwrap_or_default()) % step == T::default() {
                Ok(value)
            } else {
                Err(EncodeError::NotAStep)
            }
        }
        _ => Ok(value),
    }
}

fn parse<T: FromStr>(s: &str) -> Result<T, EncodeError> {
    s.trim().parse().map_err(|_| EncodeError::Invalid)
}

fn encode_i16(v: i16) -> [u8; 2] {
    v.to_be_bytes()
}

impl CanParam for BoolParam {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        decode_i16(data).map(|v| v != 0).map(Value::Bool)
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        match s.trim() {
            "true" | "1" | "on" | "ON" => Ok(encode_i16(1)),
            "false" | "0" | "off" | "OFF" => Ok(encode_i16(0)),
            _ => Err(EncodeError::Invalid),
        }
    }
}

impl CanParam for I8Param {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        decode_i8(data).map(Value::I8)
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        let v: i8 = parse(s).map_err(|_| out_of_range_if_integer(s))?;
        if v == i8::MIN {
            return Err(EncodeError::OutOfRange);
        }
        let v = on_step(in_range(v, self.min, self.max)?, self.min, self.step)?;
        Ok([v as u8, 0])
    }
}

impl CanParam for I16Param {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        decode_i16(data).map(Value::I16)
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        let v: i16 = parse(s).map_err(|_| out_of_range_if_integer(s))?;
        if v == i16::MIN {
            return Err(EncodeError::OutOfRange);
        }
        let v = on_step(in_range(v, self.min, self.max)?, self.min, self.step)?;
        Ok(encode_i16(v))
    }
}

impl CanParam for U16Param {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        decode_opt_u16(data).map(Value::U16)
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        let v: u16 = parse(s).map_err(|_| out_of_range_if_integer(s))?;
        if v == 0x8000 {
            return Err(EncodeError::OutOfRange);
        }
        let v = on_step(in_range(v, self.min, self.max)?, self.min, self.step)?;
        Ok(v.to_be_bytes())
    }
}

/// An integer that doesn't fit is out of range, anything else invalid
fn out_of_range_if_integer(s: &str) -> EncodeError {
    if s.trim().parse::<i128>().is_ok() {
        EncodeError::OutOfRange
    } else {
        EncodeError::Invalid
    }
}

impl CanParam for DecParam {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        decode_i16(data)
            .map(|v| Decimal::new(v.into(), self.scale))
            .map(Value::Dec)
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        let dec = Decimal::from_str(s.trim()).map_err(|_| EncodeError::Invalid)?;
        let dec = on_step(in_range(dec, self.min, self.max)?, self.min, self.step)?;
        // in steps of the scale: 21.50 is fine with a scale of 1, 21.55 isn't
        let mut scaled = dec.normalize();
        if scaled.scale() > self.scale {
            return Err(EncodeError::NotAStep);
        }
        scaled.rescale(self.scale);
        let raw: i16 = scaled
            .mantissa()
            .try_into()
            .map_err(|_| EncodeError::OutOfRange)?;
        if raw == i16::MIN {
            return Err(EncodeError::OutOfRange);
        }
        Ok(encode_i16(raw))
    }
}

impl CanParam for EnumParam<u8> {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        let value = decode_u8(data);
        let code = self
            .variants
            .iter()
            .find(|v| v.value == value)
            .map(|v| v.code);
        Some(Value::Enum8(value, code))
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        self.variants
            .iter()
            .find(|v| v.code.as_str() == s.trim())
            .map(|v| [v.value, 0])
            .ok_or(EncodeError::UnknownOption)
    }
}

impl CanParam for EnumParam<u16> {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        let value = decode_u16(data);
        let code = self
            .variants
            .iter()
            .find(|v| v.value == value)
            .map(|v| v.code);
        Some(Value::Enum16(value, code))
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        self.variants
            .iter()
            .find(|v| v.code.as_str() == s.trim())
            .map(|v| v.value.to_be_bytes())
            .ok_or(EncodeError::UnknownOption)
    }
}

/// A time of day in quarter hours: `06:15` → 25
fn encode_time(s: &str) -> Result<u8, EncodeError> {
    let (hour, minute) = s.trim().split_once(':').ok_or(EncodeError::Invalid)?;
    let hour: u8 = parse(hour)?;
    let minute: u8 = parse(minute)?;
    if hour > 24 || minute >= 60 || (hour == 24 && minute != 0) {
        return Err(EncodeError::OutOfRange);
    }
    let time = Time::new(hour, minute).ok_or(EncodeError::NotAStep)?;
    Ok(time.hour() * 4 + time.minute() / 15)
}

impl CanParam for TimeParam {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        Time::new(data[1] / 4, (data[1] % 4) * 15).map(Value::Time)
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        Ok([0, encode_time(s)?])
    }
}

/// No time range: the slot is unused
const NO_TIME_RANGE: [u8; 2] = [0x80, 0x80];

impl CanParam for TimeRangeParam {
    fn decode(&self, data: [u8; 2]) -> Option<Value> {
        if data[0] == 0x80 {
            return None;
        }
        // FIXME better handling if start/end don't parse. At least do some logging or
        // mark the value as errnous.
        let start = Time::new(data[0] / 4, (data[0] % 4) * 15)?;
        let end = Time::new(data[1] / 4, (data[1] % 4) * 15)?;
        Some(Value::TimeRange(TimeRange { start, end }))
    }
    fn encode(&self, s: &str) -> Result<[u8; 2], EncodeError> {
        if s.trim().is_empty() {
            return Ok(NO_TIME_RANGE);
        }
        let (start, end) = s.split_once('-').ok_or(EncodeError::Invalid)?;
        let (start, end) = (encode_time(start)?, encode_time(end)?);
        if start > end {
            return Err(EncodeError::OutOfRange);
        }
        Ok([start, end])
    }
}

fn decode_i8(data: [u8; 2]) -> Option<i8> {
    let v = data[0] as i8;
    if v == i8::MIN { None } else { Some(v) }
}

fn decode_i16(data: [u8; 2]) -> Option<i16> {
    let v = ((data[0] as i16) << 8) + (data[1] as i16);
    if v == i16::MIN { None } else { Some(v) }
}

/// Unsigned counterpart of `decode_i16`: 0x8000 still marks a missing value,
/// so a counter that is exactly at 32768 is reported as missing.
fn decode_opt_u16(data: [u8; 2]) -> Option<u16> {
    let v = decode_u16(data);
    if v == 0x8000 { None } else { Some(v) }
}

fn decode_u8(data: [u8; 2]) -> u8 {
    data[0]
}

fn decode_u16(data: [u8; 2]) -> u16 {
    ((data[0] as u16) << 8) + (data[1] as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;

    fn param(name: &str) -> &'static Param {
        let catalog: &'static Catalog = Box::leak(Box::new(Catalog::load().unwrap()));
        catalog.param_by_name(name).unwrap()
    }

    /// The value encoded, decoded again, as text
    fn round_trip(name: &str, value: &str) -> String {
        let param = param(name);
        let data = param.encode(value).unwrap();
        param.decode(data).unwrap().to_string()
    }

    #[test]
    fn dec() {
        let param = param("max_feed_temp");
        // 20-90 °C in steps of 1, a tenth of a degree on the bus
        assert_eq!(param.encode("25.0"), Ok([0x00, 0xFA]));
        assert_eq!(param.encode("26"), Ok([0x01, 0x04]));
        assert_eq!(param.encode("25.5"), Err(EncodeError::NotAStep));
        assert_eq!(param.encode("warm"), Err(EncodeError::Invalid));
        assert_eq!(param.encode("91"), Err(EncodeError::OutOfRange));
        assert_eq!(round_trip("max_feed_temp", "40"), "40.0");
    }

    #[test]
    fn time_range() {
        let param = param("hc_auto_1_mon_1");
        assert_eq!(param.encode("00:00-24:00"), Ok([0x00, 0x60]));
        assert_eq!(param.encode("06:15 - 22:00"), Ok([25, 88]));
        assert_eq!(param.encode(""), Ok(NO_TIME_RANGE));
        assert_eq!(param.decode(NO_TIME_RANGE), None);
        assert_eq!(param.encode("06:10-22:00"), Err(EncodeError::NotAStep));
        assert_eq!(param.encode("22:00-06:00"), Err(EncodeError::OutOfRange));
        assert_eq!(param.encode("06:00"), Err(EncodeError::Invalid));
        assert_eq!(
            round_trip("hc_auto_1_mon_1", "06:15-22:00"),
            "06:15 - 22:00"
        );
    }

    #[test]
    fn bool_and_enum() {
        let screed = param("screed");
        assert_eq!(screed.encode("true"), Ok([0, 1]));
        assert_eq!(screed.encode("false"), Ok([0, 0]));
        assert_eq!(screed.encode("maybe"), Err(EncodeError::Invalid));
        let mode = param("operating_mode");
        let ParamType::Enum8(e) = &mode.r#type else {
            panic!("operating_mode is an enum")
        };
        let code = e.variants[0].code.to_string();
        assert_eq!(round_trip("operating_mode", &code), code);
        assert_eq!(mode.encode("no_such_mode"), Err(EncodeError::UnknownOption));
    }

    #[test]
    fn integers() {
        let party = param("party");
        // 0-360 min in steps of 15
        assert_eq!(round_trip("party", "45"), "45");
        assert_eq!(party.encode("50"), Err(EncodeError::NotAStep));
        assert_eq!(party.encode("3.5"), Err(EncodeError::Invalid));
        assert_eq!(party.encode("375"), Err(EncodeError::OutOfRange));
        assert_eq!(party.encode("99999"), Err(EncodeError::OutOfRange));
    }
}
