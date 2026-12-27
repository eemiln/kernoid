// SPDX-License-Identifier: MIT
//! Systems without a place for an icon.

use crate::Error;
use crate::menu::Content;
use crate::tray::{Look, Report};

#[derive(Debug)]
pub enum Shown {}

impl Shown {
    pub fn start(_: Look<()>, _: Content, _: Report) -> Result<Shown, Error> {
        Err(Error::Unavailable("this system has no place for the icon of a program".into()))
    }

    pub fn set(&self, _: Content) {
        match *self {}
    }

    pub fn visible(&self) -> bool {
        match *self {}
    }
}
