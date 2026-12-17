/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 *  SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
 *
 *  SPDX-License-Identifier: GPL-2.0-or-later
 */

//! Port of `components/mobileshell/components/direction.h` / `direction.cpp`.
//!
//! The original is a `QObject` whose only content is the QML-registered enum
//! `Direction::Type { None = 0, Up, Down, Left, Right }`. There is no state and
//! no implementation in `direction.cpp` besides including the header.
//!
//! NOTE(port): `Q_OBJECT` / `QML_ELEMENT` registration has no Rust equivalent;
//! the enum is exposed as a plain Rust enum with the same numeric values, and
//! the `MobileShell.Direction.<Value>` QML accessors are mirrored as associated
//! constants on [`Direction`].

/// `Direction::Type` — the direction a panel is currently moving in.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Type {
    #[default]
    None = 0,
    Up = 1,
    Down = 2,
    Left = 3,
    Right = 4,
}

impl Type {
    /// Numeric value as used by the original `Q_ENUM` (and by QML).
    pub fn to_raw(self) -> i32 {
        self as i32
    }

    /// Inverse of [`Type::to_raw`]; unknown values map to [`Type::None`],
    /// matching the default `MobileShell.Direction.None` used by the QML code.
    pub fn from_raw(value: i32) -> Self {
        match value {
            0 => Type::None,
            1 => Type::Up,
            2 => Type::Down,
            3 => Type::Left,
            4 => Type::Right,
            _ => Type::None,
        }
    }
}

impl From<Type> for i32 {
    fn from(value: Type) -> Self {
        value.to_raw()
    }
}

impl From<i32> for Type {
    fn from(value: i32) -> Self {
        Type::from_raw(value)
    }
}

/// Port of the `Direction` class: a namespace for [`Type`] values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Direction;

impl Direction {
    pub const NONE: Type = Type::None;
    pub const UP: Type = Type::Up;
    pub const DOWN: Type = Type::Down;
    pub const LEFT: Type = Type::Left;
    pub const RIGHT: Type = Type::Right;
}
