fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = |name: &str| std::env::var(name).unwrap_or_default();

    let code = release::run(&args, &mut std::io::stdout(), &mut std::io::stderr(), &env);

    std::process::exit(code);
}
