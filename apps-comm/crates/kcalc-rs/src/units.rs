// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Unit Converter engine (Length, Mass, Temperature, Data Size, Speed).

use crate::parser::format_number;

#[derive(Debug, Clone, Copy)]
pub struct UnitDef {
    pub name: &'static str,
    pub symbol: &'static str,
    /// Factor to convert to the category's base unit (ignored for Temperature).
    pub to_base: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct CategoryDef {
    pub name: &'static str,
    pub units: &'static [UnitDef],
}

pub const CATEGORIES: &[CategoryDef] = &[
    CategoryDef {
        name: "Length",
        units: &[
            UnitDef { name: "Meters", symbol: "m", to_base: 1.0 },
            UnitDef { name: "Kilometers", symbol: "km", to_base: 1000.0 },
            UnitDef { name: "Centimeters", symbol: "cm", to_base: 0.01 },
            UnitDef { name: "Millimeters", symbol: "mm", to_base: 0.001 },
            UnitDef { name: "Miles", symbol: "mi", to_base: 1609.344 },
            UnitDef { name: "Feet", symbol: "ft", to_base: 0.3048 },
            UnitDef { name: "Inches", symbol: "in", to_base: 0.0254 },
        ],
    },
    CategoryDef {
        name: "Mass",
        units: &[
            UnitDef { name: "Kilograms", symbol: "kg", to_base: 1.0 },
            UnitDef { name: "Grams", symbol: "g", to_base: 0.001 },
            UnitDef { name: "Milligrams", symbol: "mg", to_base: 1e-6 },
            UnitDef { name: "Metric Tons", symbol: "t", to_base: 1000.0 },
            UnitDef { name: "Pounds", symbol: "lb", to_base: 0.45359237 },
            UnitDef { name: "Ounces", symbol: "oz", to_base: 0.028349523125 },
        ],
    },
    CategoryDef {
        name: "Temperature",
        units: &[
            UnitDef { name: "Celsius", symbol: "°C", to_base: 1.0 },
            UnitDef { name: "Fahrenheit", symbol: "°F", to_base: 1.0 },
            UnitDef { name: "Kelvin", symbol: "K", to_base: 1.0 },
        ],
    },
    CategoryDef {
        name: "Data Size",
        units: &[
            UnitDef { name: "Bytes", symbol: "B", to_base: 1.0 },
            UnitDef { name: "Kilobytes", symbol: "KB", to_base: 1024.0 },
            UnitDef { name: "Megabytes", symbol: "MB", to_base: 1024.0 * 1024.0 },
            UnitDef { name: "Gigabytes", symbol: "GB", to_base: 1024.0 * 1024.0 * 1024.0 },
            UnitDef { name: "Terabytes", symbol: "TB", to_base: 1024.0 * 1024.0 * 1024.0 * 1024.0 },
            UnitDef { name: "Bits", symbol: "b", to_base: 0.125 },
        ],
    },
    CategoryDef {
        name: "Speed",
        units: &[
            UnitDef { name: "km/h", symbol: "km/h", to_base: 1.0 / 3.6 },
            UnitDef { name: "m/s", symbol: "m/s", to_base: 1.0 },
            UnitDef { name: "mph", symbol: "mph", to_base: 0.44704 },
            UnitDef { name: "Knots", symbol: "kn", to_base: 1852.0 / 3600.0 },
        ],
    },
];

pub fn convert(cat_idx: usize, from_idx: usize, to_idx: usize, input: f64) -> f64 {
    let Some(cat) = CATEGORIES.get(cat_idx) else {
        return input;
    };
    let Some(from_u) = cat.units.get(from_idx) else {
        return input;
    };
    let Some(to_u) = cat.units.get(to_idx) else {
        return input;
    };

    if cat.name == "Temperature" {
        let celsius = match from_u.symbol {
            "°C" => input,
            "°F" => (input - 32.0) * 5.0 / 9.0,
            "K" => input - 273.15,
            _ => input,
        };
        return match to_u.symbol {
            "°C" => celsius,
            "°F" => celsius * 9.0 / 5.0 + 32.0,
            "K" => celsius + 273.15,
            _ => celsius,
        };
    }

    input * from_u.to_base / to_u.to_base
}

pub fn convert_text(cat_idx: usize, from_idx: usize, to_idx: usize, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-" || trimmed == "." {
        return "0".into();
    }
    match trimmed.parse::<f64>() {
        Ok(v) => format_number(convert(cat_idx, from_idx, to_idx, v)),
        Err(_) => "0".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_length_and_temp_and_data() {
        assert_eq!(convert_text(0, 1, 0, "2.5"), "2500"); // 2.5 km -> 2500 m
        assert_eq!(convert_text(2, 0, 1, "100"), "212"); // 100 C -> 212 F
        assert_eq!(convert_text(2, 1, 0, "32"), "0"); // 32 F -> 0 C
        assert_eq!(convert_text(2, 0, 2, "0"), "273.15"); // 0 C -> 273.15 K
        assert_eq!(convert_text(3, 3, 2, "1"), "1024"); // 1 GB -> 1024 MB
        assert_eq!(convert_text(4, 0, 1, "36"), "10"); // 36 km/h -> 10 m/s
    }
}
