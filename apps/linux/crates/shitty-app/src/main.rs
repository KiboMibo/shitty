//! Entrypoint for the Linux `shitty` iced 0.14 terminal application.

use shitty_app::{app, cli, ipc};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let parsed = match cli::parse(&args) {
        Ok(cli) => cli,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(1);
        }
    };

    if let Some(print) = parsed.print {
        match print {
            cli::Print::Version => println!("{}", cli::version_string()),
            cli::Print::Help => {
                println!("{}", cli::version_string());
                print!("{}", cli::USAGE);
            }
            cli::Print::Config => print!("{}", cli::example_config()),
        }
        return;
    }

    if parsed.toggle_quick {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        match rt.block_on(ipc::toggle_client()) {
            Ok(_) => return,
            Err(e) => {
                eprintln!("shitty: --toggle-quick: {e}");
                std::process::exit(1);
            }
        }
    }

    let result = iced::daemon(move || app::boot(parsed.clone()), app::update, app::view)
        .title(app::title)
        .theme(app::theme)
        .subscription(app::subscription)
        .run();

    if let Err(e) = result {
        eprintln!("shitty: {e}");
        std::process::exit(1);
    }
}
