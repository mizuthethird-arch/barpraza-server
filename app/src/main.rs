use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("secrets") {
        return app::cli::secrets::run();
    }
    app::start();
    ExitCode::SUCCESS
}
