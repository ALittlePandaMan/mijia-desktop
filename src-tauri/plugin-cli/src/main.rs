use mijia_plugin_cli::{check_path, run_fixture_test};
use std::{env, path::PathBuf, process::ExitCode};

fn print_usage() {
    eprintln!(
        "Usage:\n  mijia-plugin-cli check <dir|zip>\n  mijia-plugin-cli test <dir> --fixture <mock.json>"
    );
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, target] if cmd == "check" => match check_path(&PathBuf::from(target)) {
            Ok(report) => {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{}", serde_json::json!({ "ok": false, "error": err }));
                ExitCode::FAILURE
            }
        },
        [cmd, target, flag, fixture] if cmd == "test" && flag == "--fixture" => {
            match run_fixture_test(&PathBuf::from(target), &PathBuf::from(fixture)).await {
                Ok(report) => {
                    println!("{}", serde_json::to_string_pretty(&report).unwrap());
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{}", serde_json::json!({ "ok": false, "error": err }));
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            print_usage();
            ExitCode::FAILURE
        }
    }
}
