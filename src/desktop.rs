use std::{
    io::{self, BufRead},
    path::Path,
    sync::{Mutex, mpsc},
};

use dropmesh::HostUi;
use qrcodegen::{QrCode, QrCodeEcc};

pub struct Desktop {
    fingerprint: String,
    answers: Mutex<mpsc::Receiver<bool>>,
}

impl Desktop {
    pub fn new(fingerprint: String, stop: impl FnOnce() + Send + 'static) -> Self {
        let (send, answers) = mpsc::sync_channel(0);
        std::thread::spawn(move || {
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                match line.as_str() {
                    "yes" | "no" => {
                        if send.send(line == "yes").is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
            // Closing the desktop window also closes its pipe, even on a crash.
            stop();
        });
        Self {
            fingerprint,
            answers: Mutex::new(answers),
        }
    }
}

impl HostUi for Desktop {
    fn ready(&self, origin: &str, invite: &str) {
        let url = format!("{origin}/#{invite}");
        println!("ready {url}");
        if let Ok(code) = QrCode::encode_text(&url, QrCodeEcc::Medium) {
            let mut bits = String::new();
            for y in 0..code.size() {
                for x in 0..code.size() {
                    bits.push(if code.get_module(x, y) { '1' } else { '0' });
                }
            }
            println!("qr {bits}");
        }
        println!("fingerprint {}", self.fingerprint);
    }

    fn pairing(&self, code: &str) {
        println!("pairing {code}");
    }

    fn approve(&self, prompt: &str) -> bool {
        let answers = self.answers.lock().unwrap();
        println!("approve {prompt}");
        answers.recv().unwrap_or(false)
    }

    fn connected(&self) {
        println!("paired");
    }

    fn progress(&self, verified: u64, size: u64) {
        println!("progress {verified} {size}");
    }

    fn failed(&self) {
        println!("failed");
    }

    fn cancelled(&self) {
        println!("cancelled");
    }

    fn confirmed(&self) {
        println!("confirmed");
    }

    fn saved(&self, _: &Path) {
        println!("saved");
    }
}
