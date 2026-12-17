//! The subcommands that talk to something over a stream: `mcp` on stdio (through the real
//! binary, which owns stdin and stdout) and `control` to a running app's port.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};

use crate::invoke;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_loopcraft-cli"))
}

#[test]
fn mcp_writes_nothing_but_protocol_messages_to_stdout() {
    let mut child = binary().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2024-11-05","capabilities":{{}},"clientInfo":{{"name":"t","version":"1"}}}}}}"#).unwrap();
    writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stderr.is_empty(), "{}", String::from_utf8_lossy(&output.stderr));
    let lines: Vec<_> = String::from_utf8(output.stdout).unwrap().lines().map(str::to_string).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    for line in lines {
        assert_eq!(serde_json::from_str::<serde_json::Value>(&line).unwrap()["jsonrpc"], "2.0", "{line}");
    }
}

#[test]
fn mcp_ends_quietly_when_stdin_is_closed() {
    let output = binary().arg("mcp").stdin(Stdio::null()).output().unwrap();
    assert_eq!((output.status.code(), output.stdout.is_empty(), output.stderr.is_empty()), (Some(0), true, true));
}

/// A port nothing listens on.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn control_and_the_bridge_name_the_port_when_the_app_is_not_there() {
    let port = free_port().to_string();
    let got = invoke(["control", port.as_str(), "engine.inspect"]);
    assert_eq!((got.code, got.out.as_str()), (1, ""));
    assert!(got.err.starts_with(&format!("error: cannot reach the app on port {port}")), "{}", got.err);
    let output = binary().args(["mcp", "--bridge", port.as_str()]).stdin(Stdio::null()).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(err.contains("cannot reach the app") && err.contains("loopcraft --control"), "{err}");
    assert!(output.stdout.is_empty());
}

#[test]
fn control_prints_the_reply_or_fails_with_the_apps_message() {
    for (reply, code, out, err) in [
        (r#"{"id":1,"ok":true,"result":{"tempo":90}}"#, 0, "{\"tempo\":90}\n", ""),
        (r#"{"id":1,"ok":false,"error":"no such method"}"#, 1, "", "error: no such method\n"),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut request).unwrap();
            let request: serde_json::Value = serde_json::from_str(&request).unwrap();
            writeln!(&stream, "{reply}").unwrap();
            request
        });
        let got = invoke(["control", port.as_str(), "engine.inspect", r#"{"deep": true}"#]);
        assert_eq!((got.code, got.out.as_str(), got.err.as_str()), (code, out, err));
        let request = server.join().unwrap();
        assert_eq!((request["method"].as_str(), request["params"]["deep"].as_bool()), (Some("engine.inspect"), Some(true)));
    }
}

#[test]
fn control_and_mcp_arguments_are_checked_first() {
    for args in [
        vec!["control", "99999", "engine.inspect"],
        vec!["control", "port", "engine.inspect"],
        vec!["control", "9878"],
        vec!["control", "9878", "engine.inspect", "{not json"],
        vec!["mcp", "--bridge", "9878", "--demo"],
        vec!["mcp", "--bridge", "9878", "song.loopproj"],
        vec!["mcp", "--bridge", "port"],
    ] {
        let got = invoke(args.iter().copied());
        assert_eq!((got.code, got.out.as_str()), (2, ""), "{args:?}: {}", got.err);
        assert!(got.err.starts_with("error: "), "{args:?}: {}", got.err);
    }
}
