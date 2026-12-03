//! Супервизор: режимы FILL/HOLD/SERVE и бюджеты (реализация на шаге A6).
#![allow(dead_code)]

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Stopped,
    Fill,
    Hold,
    Serve,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Stopped => "STOPPED",
            Mode::Fill => "FILL",
            Mode::Hold => "HOLD",
            Mode::Serve => "SERVE",
        }
    }
}
