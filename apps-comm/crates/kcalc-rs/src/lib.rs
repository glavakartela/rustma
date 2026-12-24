// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod parser;
mod programmer;
mod units;

use parser::{evaluate, evaluate_preview, format_number, AngleMode};
use programmer::{BitOp, ProgrammerState, Radix};
use rustma_common::icons::load_icon;
use rustma_common::snapshot;
use rustma_common::store::{
    format_timestamp_short, load_calc_history, now_unix, save_calc_history, CalcHistoryEntry,
};
use slint::{ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

slint::include_modules!();

struct AppState {
    expression: String,
    angle_mode: AngleMode,
    just_evaluated: bool,
    history: Vec<CalcHistoryEntry>,
    prog: ProgrammerState,
    unit_cat: usize,
    unit_from: usize,
    unit_to: usize,
    unit_input: String,
}

impl AppState {
    fn new() -> Self {
        let history = load_calc_history();
        Self {
            expression: String::new(),
            angle_mode: AngleMode::Deg,
            just_evaluated: false,
            history,
            prog: ProgrammerState::default(),
            unit_cat: 0,
            unit_from: 1, // km
            unit_to: 0,   // m
            unit_input: "1".into(),
        }
    }

    fn sync_calc_ui(&self, ui: &MainWindow) {
        ui.set_expression(SharedString::from(&self.expression));
        ui.set_angle_deg(self.angle_mode == AngleMode::Deg);
        if self.expression.trim().is_empty() {
            ui.set_result_preview(SharedString::from("0"));
            ui.set_has_error(false);
        } else if let Some(v) = evaluate_preview(&self.expression, self.angle_mode) {
            ui.set_result_preview(SharedString::from(format_number(v)));
            ui.set_has_error(false);
        } else {
            // Incomplete expression while typing: keep calm preview without flashing red
            ui.set_has_error(false);
        }
    }

    fn sync_history_ui(&self, ui: &MainWindow) {
        let rows: Vec<HistoryRow> = self
            .history
            .iter()
            .map(|h| HistoryRow {
                expression: SharedString::from(&h.expression),
                result: SharedString::from(&h.result),
                timestamp: SharedString::from(format_timestamp_short(h.timestamp)),
            })
            .collect();
        ui.set_history_items(ModelRc::new(VecModel::from(rows)));
    }

    fn sync_prog_ui(&self, ui: &MainWindow) {
        ui.set_prog_radix(self.prog.radix as i32);
        ui.set_prog_hint(SharedString::from(&self.prog.expression_hint));
        ui.set_prog_hex(SharedString::from(self.prog.hex_str()));
        ui.set_prog_dec(SharedString::from(self.prog.dec_str()));
        ui.set_prog_oct(SharedString::from(self.prog.oct_str()));
        ui.set_prog_bin(SharedString::from(self.prog.bin_str()));
    }

    fn sync_units_ui(&self, ui: &MainWindow) {
        let cat = &units::CATEGORIES[self.unit_cat];
        let f = &cat.units[self.unit_from];
        let t = &cat.units[self.unit_to];
        ui.set_unit_category(self.unit_cat as i32);
        ui.set_unit_from_name(SharedString::from(f.name));
        ui.set_unit_from_symbol(SharedString::from(f.symbol));
        ui.set_unit_to_name(SharedString::from(t.name));
        ui.set_unit_to_symbol(SharedString::from(t.symbol));
        ui.set_unit_input(SharedString::from(&self.unit_input));
        let out = units::convert_text(self.unit_cat, self.unit_from, self.unit_to, &self.unit_input);
        ui.set_unit_output(SharedString::from(out));
    }

    fn append_token(&mut self, tok: &str) {
        let is_op = matches!(tok, "+" | "-" | "×" | "÷" | "^" | "^2" | "%" | "!");
        if self.just_evaluated {
            if !is_op {
                self.expression.clear();
            }
            self.just_evaluated = false;
        }
        self.expression.push_str(tok);
    }

    fn smart_parens(&mut self) {
        if self.just_evaluated {
            self.expression.clear();
            self.just_evaluated = false;
        }
        let open = self.expression.chars().filter(|&c| c == '(').count();
        let close = self.expression.chars().filter(|&c| c == ')').count();
        let last = self.expression.chars().last();
        let can_close = open > close
            && matches!(
                last,
                Some(c) if c.is_ascii_digit() || c == ')' || c == 'π' || c == 'e' || c == '!' || c == '%'
            );
        if can_close {
            self.expression.push(')');
        } else {
            self.expression.push('(');
        }
    }

    fn backspace(&mut self) {
        self.just_evaluated = false;
        // Remove trailing function name with '(' cleanly if present
        for func in [
            "asin(", "acos(", "atan(", "sin(", "cos(", "tan(", "log(", "ln(", "exp(", "inv(", "√(",
        ] {
            if self.expression.ends_with(func) {
                let new_len = self.expression.len() - func.len();
                self.expression.truncate(new_len);
                return;
            }
        }
        self.expression.pop();
    }

    fn eval_commit(&mut self, ui: &MainWindow) {
        let raw = self.expression.trim().to_string();
        if raw.is_empty() {
            return;
        }
        // Auto-close unmatched parentheses on '=' just like Kalk
        let open = raw.chars().filter(|&c| c == '(').count();
        let close = raw.chars().filter(|&c| c == ')').count();
        let mut expr = raw.clone();
        for _ in 0..open.saturating_sub(close) {
            expr.push(')');
        }
        match evaluate(&expr, self.angle_mode) {
            Ok(val) => {
                let res = format_number(val);
                if expr != res {
                    self.history.insert(
                        0,
                        CalcHistoryEntry {
                            expression: expr,
                            result: res.clone(),
                            timestamp: now_unix(),
                        },
                    );
                    self.history.truncate(100);
                    let _ = save_calc_history(&self.history);
                    self.sync_history_ui(ui);
                }
                self.expression = res.clone();
                self.just_evaluated = true;
                ui.set_expression(SharedString::from(&self.expression));
                ui.set_result_preview(SharedString::from(res));
                ui.set_has_error(false);
            }
            Err(err) => {
                ui.set_result_preview(SharedString::from(err.to_string()));
                ui.set_has_error(true);
            }
        }
    }
}

fn parse_debug_page(args: &[String]) -> Option<String> {
    for i in 1..args.len() {
        if args[i] == "--debug-page" {
            if let Some(val) = args.get(i + 1) {
                return Some(val.to_lowercase());
            }
        }
    }
    std::env::var("RUSTMA_DEBUG_PAGE").ok().map(|v| v.to_lowercase())
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("kcalc-rs: {err}");
            1
        }
    }
}

fn run_inner(args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = MainWindow::new()?;
    ui.set_icon_history(load_icon("shallow-history", 20));
    ui.set_icon_history_large(load_icon("shallow-history", 48));
    ui.set_icon_backspace(load_icon("edit-clear", 22));
    ui.set_icon_delete(load_icon("edit-delete", 20));
    ui.set_icon_back(load_icon("go-previous", 20));
    ui.set_icon_swap(load_icon("gtk-convert", 16));

    let state = Rc::new(RefCell::new(AppState::new()));

    // Apply optional debug page/state for visual verification screenshots
    let mut snapshot_tag = "kcalc-basic".to_string();
    if let Some(page) = parse_debug_page(args) {
        let mut st = state.borrow_mut();
        match page.as_str() {
            "basic" => {
                ui.set_active_mode(0);
                st.expression = "128 × (4 + 2.5)".into();
                snapshot_tag = "kcalc-basic".into();
            }
            "scientific" | "sci" => {
                ui.set_active_mode(1);
                st.expression = "sin(30) + ln(e) × 5!".into();
                snapshot_tag = "kcalc-scientific".into();
            }
            "programmer" | "prog" | "binary" => {
                ui.set_active_mode(2);
                st.prog.radix = Radix::Hex;
                st.prog.value = 0xCAFE;
                st.prog.expression_hint = "C000 OR AFE =".into();
                snapshot_tag = "kcalc-programmer".into();
            }
            "converter" | "units" => {
                ui.set_active_mode(3);
                st.unit_cat = 0;
                st.unit_from = 1;
                st.unit_to = 4;
                st.unit_input = "42.195".into();
                snapshot_tag = "kcalc-converter".into();
            }
            "history" => {
                ui.set_active_mode(0);
                ui.set_show_history(true);
                snapshot_tag = "kcalc-history".into();
            }
            _ => {}
        }
    }

    {
        let st = state.borrow();
        st.sync_calc_ui(&ui);
        st.sync_history_ui(&ui);
        st.sync_prog_ui(&ui);
        st.sync_units_ui(&ui);
    }

    // Basic & Scientific callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_calc_append(move |tok| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.append_token(tok.as_str());
            st.sync_calc_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_calc_clear(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.expression.clear();
            st.just_evaluated = false;
            st.sync_calc_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_calc_backspace(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.backspace();
            st.sync_calc_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_calc_parens(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.smart_parens();
            st.sync_calc_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_calc_equals(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.eval_commit(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_angle_mode(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.angle_mode = match st.angle_mode {
                AngleMode::Deg => AngleMode::Rad,
                AngleMode::Rad => AngleMode::Deg,
            };
            st.sync_calc_ui(&ui);
        });
    }

    // History callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_history_insert(move |val| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.append_token(val.as_str());
            st.sync_calc_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_history_clear(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.history.clear();
            let _ = save_calc_history(&st.history);
            st.sync_history_ui(&ui);
        });
    }

    // Programmer callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_prog_set_radix(move |r| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.prog.radix = match r {
                16 => Radix::Hex,
                10 => Radix::Dec,
                8 => Radix::Oct,
                _ => Radix::Bin,
            };
            st.sync_prog_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_prog_digit(move |d| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.prog.push_digit(d.max(0) as u32);
            st.sync_prog_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_prog_op(move |op| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            let parsed = match op.as_str() {
                "ADD" => BitOp::Add,
                "SUB" => BitOp::Sub,
                "MUL" => BitOp::Mul,
                "DIV" => BitOp::Div,
                "AND" => BitOp::And,
                "OR" => BitOp::Or,
                "XOR" => BitOp::Xor,
                "SHL" => BitOp::Shl,
                "SHR" => BitOp::Shr,
                _ => return,
            };
            st.prog.set_op(parsed);
            st.sync_prog_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_prog_not(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.prog.bitwise_not();
            st.sync_prog_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_prog_clear(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.prog.clear();
            st.sync_prog_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_prog_backspace(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.prog.backspace();
            st.sync_prog_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_prog_equals(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.prog.equals();
            st.sync_prog_ui(&ui);
        });
    }

    // Unit converter callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_unit_select_category(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            let idx = (idx as usize).min(units::CATEGORIES.len() - 1);
            st.unit_cat = idx;
            st.unit_from = 0;
            st.unit_to = if units::CATEGORIES[idx].units.len() > 1 { 1 } else { 0 };
            st.sync_units_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_unit_step_from(move |delta| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            let len = units::CATEGORIES[st.unit_cat].units.len() as isize;
            st.unit_from = ((st.unit_from as isize + delta as isize).rem_euclid(len)) as usize;
            st.sync_units_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_unit_step_to(move |delta| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            let len = units::CATEGORIES[st.unit_cat].units.len() as isize;
            st.unit_to = ((st.unit_to as isize + delta as isize).rem_euclid(len)) as usize;
            st.sync_units_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_unit_swap(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            let tmp = st.unit_from;
            st.unit_from = st.unit_to;
            st.unit_to = tmp;
            st.sync_units_ui(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_unit_key(move |k| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            match k.as_str() {
                "DEL" => {
                    st.unit_input.pop();
                }
                "CLEAR" => {
                    st.unit_input.clear();
                }
                "SIGN" => {
                    if st.unit_input.starts_with('-') {
                        st.unit_input.remove(0);
                    } else if !st.unit_input.is_empty() {
                        st.unit_input.insert(0, '-');
                    }
                }
                "." => {
                    if !st.unit_input.contains('.') {
                        if st.unit_input.is_empty() {
                            st.unit_input.push('0');
                        }
                        st.unit_input.push('.');
                    }
                }
                d => {
                    if st.unit_input == "0" {
                        st.unit_input.clear();
                    }
                    st.unit_input.push_str(d);
                }
            }
            st.sync_units_ui(&ui);
        });
    }

    // Physical keyboard support across all modes
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_physical_key(move |key| {
            let Some(ui) = weak.upgrade() else { return };
            let mode = ui.get_active_mode();
            let mut st = st.borrow_mut();
            let k = key.as_str();
            match mode {
                0 | 1 => match k {
                    "ENTER" | "=" => st.eval_commit(&ui),
                    "BACKSPACE" => {
                        st.backspace();
                        st.sync_calc_ui(&ui);
                    }
                    "CLEAR" => {
                        st.expression.clear();
                        st.just_evaluated = false;
                        st.sync_calc_ui(&ui);
                    }
                    "*" => {
                        st.append_token("×");
                        st.sync_calc_ui(&ui);
                    }
                    "/" => {
                        st.append_token("÷");
                        st.sync_calc_ui(&ui);
                    }
                    other
                        if other.len() == 1
                            && "0123456789.+-^()%!e".contains(other) =>
                    {
                        st.append_token(other);
                        st.sync_calc_ui(&ui);
                    }
                    _ => {}
                },
                2 => match k {
                    "ENTER" | "=" => {
                        st.prog.equals();
                        st.sync_prog_ui(&ui);
                    }
                    "BACKSPACE" => {
                        st.prog.backspace();
                        st.sync_prog_ui(&ui);
                    }
                    "CLEAR" => {
                        st.prog.clear();
                        st.sync_prog_ui(&ui);
                    }
                    "+" => { st.prog.set_op(BitOp::Add); st.sync_prog_ui(&ui); }
                    "-" => { st.prog.set_op(BitOp::Sub); st.sync_prog_ui(&ui); }
                    "*" => { st.prog.set_op(BitOp::Mul); st.sync_prog_ui(&ui); }
                    "/" => { st.prog.set_op(BitOp::Div); st.sync_prog_ui(&ui); }
                    "&" => { st.prog.set_op(BitOp::And); st.sync_prog_ui(&ui); }
                    "|" => { st.prog.set_op(BitOp::Or); st.sync_prog_ui(&ui); }
                    "^" => { st.prog.set_op(BitOp::Xor); st.sync_prog_ui(&ui); }
                    "~" => { st.prog.bitwise_not(); st.sync_prog_ui(&ui); }
                    other if other.len() == 1 => {
                        if let Some(d) = other.chars().next().and_then(|c| c.to_digit(16)) {
                            st.prog.push_digit(d);
                            st.sync_prog_ui(&ui);
                        }
                    }
                    _ => {}
                },
                3 => match k {
                    "BACKSPACE" => {
                        st.unit_input.pop();
                        st.sync_units_ui(&ui);
                    }
                    "CLEAR" => {
                        st.unit_input.clear();
                        st.sync_units_ui(&ui);
                    }
                    "." => {
                        if !st.unit_input.contains('.') {
                            st.unit_input.push('.');
                            st.sync_units_ui(&ui);
                        }
                    }
                    "-" => {
                        if st.unit_input.starts_with('-') {
                            st.unit_input.remove(0);
                        } else {
                            st.unit_input.insert(0, '-');
                        }
                        st.sync_units_ui(&ui);
                    }
                    other if other.len() == 1 && other.chars().all(|c| c.is_ascii_digit()) => {
                        st.unit_input.push_str(other);
                        st.sync_units_ui(&ui);
                    }
                    _ => {}
                },
                _ => {}
            }
        });
    }

    snapshot::arm(&ui, &snapshot_tag);
    ui.run()
}
