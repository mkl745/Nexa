use std::env;
use std::fs;
use std::path::PathBuf;

use nexa_ast::Surface;
use nexa_diag::Diagnostics;
use nexa_format::format_program;
use nexa_lexer::lex;
use nexa_parser::parse;
use nexa_source::SourceMap;

fn main() {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "help".to_string());
    let surface = match args.next().as_deref() {
        Some("--surface") => parse_surface(args.next().as_deref().unwrap_or("compact")),
        Some(path) => {
            run(&command, path, Surface::Compact);
            return;
        }
        None => Surface::Compact,
    };
    let Some(path) = args.next() else {
        print_help();
        return;
    };
    run(&command, &path, surface);
}

fn parse_surface(value: &str) -> Surface {
    match value {
        "pro" => Surface::Pro,
        "mixed" => Surface::Mixed,
        _ => Surface::Compact,
    }
}

fn run(command: &str, path: &str, surface: Surface) {
    let path_buf = PathBuf::from(path);
    let source = match fs::read_to_string(&path_buf) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("nexa: cannot read {path}: {error}");
            std::process::exit(2);
        }
    };
    let mut sources = SourceMap::new();
    let file = sources.add_file(path_buf, source.clone());
    match command {
        "tokens" => {
            let result = lex(file, &source);
            for token in &result.tokens {
                println!(
                    "{}\t{}..{}\t{:?}",
                    token.kind.name(),
                    token.span.start.0,
                    token.span.end.0,
                    token.text
                );
            }
            print_diagnostics(&result.diagnostics, &sources);
        }
        "parse" => {
            let result = parse(file, &source, surface);
            println!("{:#?}", result.program);
            print_diagnostics(&result.diagnostics, &sources);
            if result.diagnostics.has_errors() {
                std::process::exit(1);
            }
        }
        "check" => {
            let result = parse(file, &source, surface);
            print_diagnostics(&result.diagnostics, &sources);
            if result.diagnostics.has_errors() {
                std::process::exit(1);
            }
            let unit = nexa_sema::model::SourceUnit {
                file,
                module_path: Vec::new(),
                program: result.program,
            };
            let (model, diagnostics) = nexa_sema::analyze(vec![unit], &mut sources, surface);
            print_diagnostics(&diagnostics, &sources);
            if diagnostics.has_errors() {
                std::process::exit(1);
            }
            println!(
                "check passed: {} function(s) analyzed",
                model.functions.len()
            );
        }
        "fmt" => {
            let result = parse(file, &source, surface);
            print_diagnostics(&result.diagnostics, &sources);
            match format_program(&result.program, surface) {
                Ok(output) => print!("{output}"),
                Err(_) => std::process::exit(1),
            }
        }
        _ => print_help(),
    }
}

fn print_diagnostics(diagnostics: &Diagnostics, sources: &SourceMap) {
    for diagnostic in diagnostics.as_slice() {
        eprintln!("{}", diagnostic.render(sources));
    }
}

fn print_help() {
    eprintln!(
        "nexa frontend\n\nUSAGE:\n  nexa tokens <file.nx>\n  nexa parse [--surface compact|pro|mixed] <file.nx>\n  nexa check [--surface compact|pro|mixed] <file.nx>\n  nexa fmt [--surface compact|pro|mixed] <file.nx>"
    );
}
