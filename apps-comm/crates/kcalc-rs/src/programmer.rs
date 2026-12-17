// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! 64-bit integer Programmer / Binary calculator engine supporting
//! HEX, DEC, OCT, BIN radices and bitwise operations: AND, OR, XOR, NOT, <<, >>, +, -, *, /.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Radix {
    Hex = 16,
    Dec = 10,
    Oct = 8,
    Bin = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitOp {
    Add,
    Sub,
    Mul,
    Div,
    And,
    Or,
    Xor,
    Shl,
    Shr,
}

impl BitOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BitOp::Add => "+",
            BitOp::Sub => "−",
            BitOp::Mul => "×",
            BitOp::Div => "÷",
            BitOp::And => "AND",
            BitOp::Or => "OR",
            BitOp::Xor => "XOR",
            BitOp::Shl => "<<",
            BitOp::Shr => ">>",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProgrammerState {
    pub value: i64,
    pub accumulator: Option<i64>,
    pub pending_op: Option<BitOp>,
    pub fresh_input: bool,
    pub radix: Radix,
    pub expression_hint: String,
}

impl Default for ProgrammerState {
    fn default() -> Self {
        Self {
            value: 0,
            accumulator: None,
            pending_op: None,
            fresh_input: true,
            radix: Radix::Hex,
            expression_hint: String::new(),
        }
    }
}

impl ProgrammerState {
    pub fn push_digit(&mut self, digit: u32) {
        let base = self.radix as u32;
        if digit >= base {
            return;
        }
        if self.fresh_input {
            self.value = digit as i64;
            self.fresh_input = false;
        } else {
            self.value = self
                .value
                .wrapping_mul(base as i64)
                .wrapping_add(digit as i64);
        }
    }

    pub fn backspace(&mut self) {
        if self.fresh_input {
            return;
        }
        let base = self.radix as i64;
        self.value /= base;
        if self.value == 0 {
            self.fresh_input = true;
        }
    }

    pub fn clear(&mut self) {
        self.value = 0;
        self.accumulator = None;
        self.pending_op = None;
        self.fresh_input = true;
        self.expression_hint.clear();
    }

    pub fn bitwise_not(&mut self) {
        self.value = !self.value;
        self.fresh_input = true;
    }

    pub fn set_op(&mut self, op: BitOp) {
        if self.pending_op.is_some() && !self.fresh_input {
            self.equals();
        }
        self.accumulator = Some(self.value);
        self.pending_op = Some(op);
        self.fresh_input = true;
        self.expression_hint = format!("{} {}", self.format_in(self.radix), op.symbol());
    }

    pub fn equals(&mut self) {
        let (Some(lhs), Some(op)) = (self.accumulator, self.pending_op) else {
            return;
        };
        let rhs = self.value;
        let result = match op {
            BitOp::Add => lhs.wrapping_add(rhs),
            BitOp::Sub => lhs.wrapping_sub(rhs),
            BitOp::Mul => lhs.wrapping_mul(rhs),
            BitOp::Div => {
                if rhs == 0 {
                    0
                } else {
                    lhs.wrapping_div(rhs)
                }
            }
            BitOp::And => lhs & rhs,
            BitOp::Or => lhs | rhs,
            BitOp::Xor => lhs ^ rhs,
            BitOp::Shl => lhs.wrapping_shl((rhs & 63) as u32),
            BitOp::Shr => lhs.wrapping_shr((rhs & 63) as u32),
        };
        self.expression_hint = format!(
            "{} {} {} =",
            format_val(lhs, self.radix),
            op.symbol(),
            format_val(rhs, self.radix)
        );
        self.value = result;
        self.accumulator = None;
        self.pending_op = None;
        self.fresh_input = true;
    }

    pub fn format_in(&self, radix: Radix) -> String {
        format_val(self.value, radix)
    }

    pub fn hex_str(&self) -> String {
        format_grouped_hex(self.value as u64)
    }

    pub fn dec_str(&self) -> String {
        self.value.to_string()
    }

    pub fn oct_str(&self) -> String {
        format!("{:o}", self.value as u64)
    }

    pub fn bin_str(&self) -> String {
        format_grouped_bin(self.value as u64)
    }
}

fn format_val(v: i64, radix: Radix) -> String {
    match radix {
        Radix::Hex => format!("{:X}", v as u64),
        Radix::Dec => v.to_string(),
        Radix::Oct => format!("{:o}", v as u64),
        Radix::Bin => format!("{:b}", v as u64),
    }
}

fn format_grouped_hex(v: u64) -> String {
    let raw = format!("{v:X}");
    group_right(&raw, 4)
}

fn format_grouped_bin(v: u64) -> String {
    if v == 0 {
        return "0".into();
    }
    let raw = format!("{v:b}");
    let padded_len = raw.len().div_ceil(4) * 4;
    let padded = format!("{raw:0>padded_len$}");
    group_right(&padded, 4)
}

fn group_right(s: &str, step: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let from_right = chars.len() - i;
        if i > 0 && from_right % step == 0 {
            out.push(' ');
        }
        out.push(*c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hex_and_bitwise() {
        let mut st = ProgrammerState::default();
        st.radix = Radix::Hex;
        st.push_digit(0xF);
        st.push_digit(0xF);
        assert_eq!(st.dec_str(), "255");
        assert_eq!(st.oct_str(), "377");
        assert_eq!(st.bin_str(), "1111 1111");

        st.set_op(BitOp::And);
        st.push_digit(0x0);
        st.push_digit(0xF);
        st.equals();
        assert_eq!(st.hex_str(), "F");
        assert_eq!(st.dec_str(), "15");
    }

    #[test]
    fn test_shifts_and_xor() {
        let mut st = ProgrammerState::default();
        st.radix = Radix::Dec;
        st.push_digit(1);
        st.set_op(BitOp::Shl);
        st.push_digit(8);
        st.equals();
        assert_eq!(st.dec_str(), "256");
        assert_eq!(st.hex_str(), "100");
    }
}
