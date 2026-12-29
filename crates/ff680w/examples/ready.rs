//! Asks the scanner if it's ready to feed. Nothing moves.

fn main() {
    match ff680w::Scanner::open().and_then(|mut scanner| scanner.ready()) {
        Ok(()) => println!("Ready: there's paper in the tray."),
        Err(problem) => println!("{problem}"),
    }
}
