//! A command for `wget`.

use super::wanted::{Sent, Stretch, Wanted, stretches_with};
use crate::curl::Shell;
use crate::curl::write_command;
use crate::send::boundary;

pub(super) fn write(wanted: &Wanted, shell: Shell) -> String {
    let word = |text: &str| text.to_owned();
    let program = match shell {
        // In Windows PowerShell `wget` is another command.
        Shell::PowerShell => "wget.exe",
        Shell::Bash | Shell::Cmd => "wget",
    };
    let mut groups = vec![
        vec![word(program), wanted.address.clone()],
        vec![word("--output-document=-")],
        // Also the answers that are an error, and only the first one.
        vec![
            word("--content-on-error"),
            word("--max-redirect=0"),
            word("--tries=1"),
        ],
    ];
    let mut option = |name: &str, value: &str| groups.push(vec![format!("--{name}={value}")]);
    if wanted.method != "GET" || !matches!(wanted.body, Sent::Nothing) {
        option("method", &wanted.method);
    }
    if let Some((name, password)) = &wanted.user {
        // Sent at once, as the app does, and not when the server asks for them.
        option("user", name);
        option("password", password);
        option("auth-no-challenge", "on");
    } else {
        // Nor the ones that the person has for that server.
        groups.push(vec![word("--no-netrc")]);
    }
    let mut option = |name: &str, value: &str| groups.push(vec![format!("--{name}={value}")]);
    for (name, value) in wanted.joined_headers() {
        option("header", &format!("{name}: {value}"));
    }
    match &wanted.body {
        Sent::Nothing => {}
        Sent::Text(body) => option("body-data", body),
        Sent::File(path) => option("body-file", path),
        Sent::Parts(pieces) => {
            let boundary = boundary();
            option(
                "header",
                &format!("Content-Type: multipart/form-data; boundary={boundary}"),
            );
            // Files are left out before: it takes one text, or one file.
            let body: String = stretches_with(pieces, &boundary)
                .into_iter()
                .map(|stretch| match stretch {
                    Stretch::Text(text) => text,
                    Stretch::Boundary | Stretch::File(_) => String::new(),
                })
                .collect();
            option("body-data", &body);
        }
    }
    write_command(&groups, shell)
}
