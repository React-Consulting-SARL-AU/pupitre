use contract::Pkgmgr;

const ESC: &str = "\x1b";

/// A small deterministic sequence: the same demo prints the same journal every run.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1))
    }

    pub fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);

        (self.0 >> 33) % below.max(1)
    }
}

pub fn seed_of(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// What a process prints while it starts, as its own tool prints it, colours and redraws included.
pub fn startup(pkgmgr: Pkgmgr, id: &str, port: u16) -> Vec<String> {
    match pkgmgr {
        Pkgmgr::Gradle => {
            let mut lines = vec![
                "Starting a Gradle Daemon (subsequent builds will be faster)".to_owned(),
                "> Task :compileJava".to_owned(),
            ];

            for percent in [12, 37, 64, 88] {
                let filled = percent / 10;
                let bar = format!(
                    "<{}{}> {percent}% EXECUTING [{}s]",
                    "=".repeat(filled),
                    "-".repeat(10 - filled),
                    percent / 9
                );

                lines.push(format!("{bar}{ESC}[1A\r{ESC}[K> Task :compileJava"));
            }

            lines.extend([
                format!("\r{ESC}[K> Task :bootRun"),
                String::new(),
                "  .   ____          _            __ _ _".to_owned(),
                " /\\\\ / ___'_ __ _ _(_)_ __  __ _ \\ \\ \\ \\".to_owned(),
                "( ( )\\___ | '_ | '_| | '_ \\/ _` | \\ \\ \\ \\".to_owned(),
                " =========|_|==============|___/=/_/_/_/".to_owned(),
                format!("{ESC}[32mINFO{ESC}[0m  Tomcat initialized with port {port} (http)"),
                format!("{ESC}[32mINFO{ESC}[0m  HikariPool-1 - Start completed."),
                format!("{ESC}[32mINFO{ESC}[0m  Tomcat started on port {port} (http) with context path '/'"),
                format!("{ESC}[32mINFO{ESC}[0m  Started IntranetApplication in 9.412 seconds"),
            ]);

            lines
        }
        Pkgmgr::Uv => vec![
            format!("{ESC}[2mResolved 42 packages in 3ms{ESC}[0m"),
            format!("worker {id} listening for jobs on 127.0.0.1:{port}"),
        ],
        Pkgmgr::Pnpm | Pkgmgr::Npm => vec![
            format!("> {id}@0.0.0 dev"),
            format!("> vite --port {port}"),
            String::new(),
            format!(
                "  {ESC}[32m{ESC}[1mVITE{ESC}[22m v7.3.5{ESC}[39m  ready in {ESC}[1m412{ESC}[22m ms"
            ),
            String::new(),
            format!(
                "  {ESC}[32m➜{ESC}[39m  {ESC}[1mLocal{ESC}[22m:   {ESC}[36mhttp://127.0.0.1:{port}/{ESC}[39m"
            ),
            format!("  {ESC}[2m➜  press h + enter to show help{ESC}[22m"),
        ],
        Pkgmgr::Bun | Pkgmgr::None | Pkgmgr::Service => vec![
            "$ bun run --hot src/index.ts".to_owned(),
            format!("{ESC}[2m[0.31ms]{ESC}[0m \".env.local\""),
            format!("Listening on http://127.0.0.1:{port}/"),
        ],
    }
}

/// How a process that failed said it, last lines first in the reader's eye.
pub fn failure(pkgmgr: Pkgmgr) -> Vec<String> {
    match pkgmgr {
        Pkgmgr::Uv => vec![
            "Traceback (most recent call last):".to_owned(),
            "  File \"/home/dev/projects/billing-worker/worker.py\", line 18, in <module>"
                .to_owned(),
            "    queue = connect(os.environ[\"BILLING_QUEUE_URL\"])".to_owned(),
            "  File \"<frozen os>\", line 714, in __getitem__".to_owned(),
            "KeyError: 'BILLING_QUEUE_URL'".to_owned(),
        ],
        _ => vec!["error: the process exited with code 1".to_owned()],
    }
}

const ROUTES: [&str; 9] = [
    "/api/invoices",
    "/api/invoices/{id}",
    "/api/customers/{id}",
    "/api/credit-notes",
    "/api/health",
    "/api/session",
    "/api/exports/{id}.csv",
    "/api/vat/rates",
    "/assets/app-{id}.js",
];

const METHODS: [&str; 4] = ["GET", "GET", "POST", "PATCH"];

/// One line of a process at work: a request, now and then a warning.
pub fn steady(pkgmgr: Pkgmgr, dice: &mut Dice, clock: &str) -> String {
    let route = ROUTES[dice.next(ROUTES.len() as u64) as usize]
        .replace("{id}", &(1000 + dice.next(9000)).to_string());
    let method = METHODS[dice.next(METHODS.len() as u64) as usize];
    let status = match dice.next(100) {
        0..=88 => 200,
        89..=93 => 201,
        94..=97 => 404,
        _ => 500,
    };
    let millis = 2 + dice.next(180);

    match pkgmgr {
        Pkgmgr::Gradle => {
            if dice.next(40) == 0 {
                format!(
                    "{clock} {ESC}[33mWARN{ESC}[0m  o.h.e.j.s.SqlExceptionHelper : SQL Warning Code: 0, SQLState: 01000"
                )
            } else {
                format!(
                    "{clock} {ESC}[32mINFO{ESC}[0m  c.e.i.web.RequestLogger : {method} {route} → {status} in {millis} ms"
                )
            }
        }
        Pkgmgr::Pnpm | Pkgmgr::Npm => {
            format!(
                "{clock} [vite] {ESC}[32mhmr update{ESC}[39m {ESC}[2m/src/pages{}.tsx{ESC}[22m",
                route.replace("/api", "")
            )
        }
        _ => {
            if status >= 500 {
                format!(
                    "{clock} {method} {route} {ESC}[31m{status}{ESC}[0m {millis}ms — error: connection to postgres lost, retrying"
                )
            } else {
                format!("{clock} {method} {route} {status} {millis}ms")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_prints_the_same_journal() {
        let mut first = Dice::new(seed_of("flyleaf-api"));
        let mut second = Dice::new(seed_of("flyleaf-api"));

        let one: Vec<String> = (0..20)
            .map(|_| steady(Pkgmgr::Bun, &mut first, "t"))
            .collect();
        let two: Vec<String> = (0..20)
            .map(|_| steady(Pkgmgr::Bun, &mut second, "t"))
            .collect();

        assert_eq!(one, two);
    }
}
