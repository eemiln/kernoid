// SPDX-License-Identifier: MIT
//! An icon with every kind of entry; it ends with "Quit", or by itself after the seconds given:
//! `cargo run -p kernoid-desktop --example tray -- 10`.

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use kernoid_desktop::{Error, Icon, Item, Look, Tray, View};

#[derive(Debug, Clone, PartialEq)]
enum Message {
    Open,
    Stop(&'static str),
    Login,
    Quit,
}

fn view(seconds: u64, login: bool) -> View<Message> {
    let vm = |name| Item::submenu(name, vec![Item::new("Stop", Message::Stop(name)), Item::note("Start")]);
    View {
        tooltip: format!("Example – {seconds} s"),
        menu: vec![
            Item::note(format!("Running for {seconds} s")),
            Item::separator(),
            Item::new("Open_example & more", Message::Open),
            vm("web"),
            vm("mail"),
            Item::check("Start at login", login, Message::Login),
            Item::separator(),
            Item::new("Quit", Message::Quit),
        ],
    }
}

/// A black ring, 36 × 36.
fn ring() -> Result<Icon, Error> {
    let pixel = |at: i32| {
        let (x, y) = (2 * (at % 36) - 35, 2 * (at / 36) - 35);
        let inside = (18 * 18..=33 * 33).contains(&(x * x + y * y));
        [0, 0, 0, if inside { 255 } else { 0 }]
    };
    Icon::rgba(36, 36, (0..36 * 36).flat_map(pixel).collect::<Vec<u8>>())
}

fn main() -> Result<(), Error> {
    let limit = std::env::args().nth(1).and_then(|seconds| seconds.parse().ok()).unwrap_or(u64::MAX);
    kernoid_desktop::run(|| {
        let (sender, messages) = channel();
        let start = Instant::now();
        let mut login = false;
        let look = Look::new("example", vec![ring()?]).template(true).on_click(Message::Open);
        let tray = Tray::start(look, view(0, login), move |message| {
            let _ = sender.send(message);
        })?;
        println!("visible: {}", tray.visible());
        loop {
            match messages.recv_timeout(Duration::from_secs(1)) {
                Ok(Message::Quit) => break,
                Ok(message) => {
                    println!("{message:?}");
                    login ^= message == Message::Login;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let seconds = start.elapsed().as_secs();
            if seconds >= limit {
                break;
            }
            tray.set(view(seconds, login));
        }
        println!("ended after {} s", start.elapsed().as_secs());
        Ok(())
    })?
}
