// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Minimal CBOR decoder (just enough for Qt's embedded plugin metadata) producing
//! `serde_json::Value`. Map keys that are integers are turned into strings.

use serde_json::{Map, Number, Value};

enum Item {
    Value(Value),
    Break,
}

pub fn decode(data: &[u8], pos: &mut usize) -> Option<Value> {
    match item(data, pos, 0)? {
        Item::Value(v) => Some(v),
        Item::Break => None,
    }
}

fn take<'a>(data: &'a [u8], pos: &mut usize, n: usize) -> Option<&'a [u8]> {
    let end = pos.checked_add(n)?;
    let slice = data.get(*pos..end)?;
    *pos = end;
    Some(slice)
}

fn uint(data: &[u8], pos: &mut usize, info: u8) -> Option<Option<u64>> {
    Some(match info {
        0..=23 => Some(info as u64),
        24 => Some(take(data, pos, 1)?[0] as u64),
        25 => Some(u16::from_be_bytes(take(data, pos, 2)?.try_into().ok()?) as u64),
        26 => Some(u32::from_be_bytes(take(data, pos, 4)?.try_into().ok()?) as u64),
        27 => Some(u64::from_be_bytes(take(data, pos, 8)?.try_into().ok()?)),
        31 => None, // indefinite length
        _ => return None,
    })
}

fn item(data: &[u8], pos: &mut usize, depth: u32) -> Option<Item> {
    if depth > 64 {
        return None;
    }
    let initial = *take(data, pos, 1)?.first()?;
    if initial == 0xff {
        return Some(Item::Break);
    }
    let (major, info) = (initial >> 5, initial & 0x1f);
    let value = match major {
        0 => Value::from(uint(data, pos, info)??),
        1 => Value::from(-1 - uint(data, pos, info)?? as i64),
        2 | 3 => {
            let mut bytes = Vec::new();
            match uint(data, pos, info)? {
                Some(len) => bytes.extend_from_slice(take(data, pos, len as usize)?),
                None => loop {
                    let b = *data.get(*pos)?;
                    if b == 0xff {
                        *pos += 1;
                        break;
                    }
                    let (_, chunk_info) = (b >> 5, b & 0x1f);
                    *pos += 1;
                    let len = uint(data, pos, chunk_info)??;
                    bytes.extend_from_slice(take(data, pos, len as usize)?);
                },
            }
            if major == 3 {
                Value::String(String::from_utf8_lossy(&bytes).into_owned())
            } else {
                Value::Null
            }
        }
        4 => {
            let mut array = Vec::new();
            match uint(data, pos, info)? {
                Some(len) => {
                    for _ in 0..len {
                        match item(data, pos, depth + 1)? {
                            Item::Value(v) => array.push(v),
                            Item::Break => return None,
                        }
                    }
                }
                None => loop {
                    match item(data, pos, depth + 1)? {
                        Item::Value(v) => array.push(v),
                        Item::Break => break,
                    }
                },
            }
            Value::Array(array)
        }
        5 => {
            let mut map = Map::new();
            let mut entry = |data: &[u8], pos: &mut usize| -> Option<bool> {
                let key = match item(data, pos, depth + 1)? {
                    Item::Value(v) => v,
                    Item::Break => return Some(false),
                };
                let value = match item(data, pos, depth + 1)? {
                    Item::Value(v) => v,
                    Item::Break => return None,
                };
                let key = match key {
                    Value::String(s) => s,
                    other => other.to_string(),
                };
                map.insert(key, value);
                Some(true)
            };
            match uint(data, pos, info)? {
                Some(len) => {
                    for _ in 0..len {
                        entry(data, pos)?;
                    }
                }
                None => while entry(data, pos)? {},
            }
            Value::Object(map)
        }
        6 => {
            // tag: skip the tag number, keep the tagged value
            uint(data, pos, info)?;
            return item(data, pos, depth + 1);
        }
        7 => match info {
            20 => Value::Bool(false),
            21 => Value::Bool(true),
            22 | 23 => Value::Null,
            25 => {
                take(data, pos, 2)?;
                Value::Null
            }
            26 => {
                let f = f32::from_be_bytes(take(data, pos, 4)?.try_into().ok()?);
                Number::from_f64(f as f64).map(Value::Number).unwrap_or(Value::Null)
            }
            27 => {
                let f = f64::from_be_bytes(take(data, pos, 8)?.try_into().ok()?);
                Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null)
            }
            24 => {
                take(data, pos, 1)?;
                Value::Null
            }
            _ => Value::Null,
        },
        _ => return None,
    };
    Some(Item::Value(value))
}
