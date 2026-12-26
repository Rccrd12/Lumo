// What the Tailscale program on this PC says, read: whether it runs, this PC's
// name on the tailnet, and what `tailscale serve` already gives an HTTPS
// address to. The app runs the program (src-tauri/src/remote.rs).

use serde_json::Value;

/// The HTTPS ports Lumo's page may take, best first: another program of the
/// user's may already be served on one.
const HTTPS_PORTS: [u16; 3] = [443, 8443, 10000];

/// This PC's name on the tailnet ("pc.tail1234.ts.net"), from `tailscale
/// status --json`; None while Tailscale is off or signed out.
pub fn own_name(status: &str) -> Option<String> {
    let said: Value = serde_json::from_str(status).ok()?;
    if said.get("BackendState")?.as_str()? != "Running" {
        return None;
    }
    let name = said.get("Self")?.get("DNSName")?.as_str()?.trim_end_matches('.').to_ascii_lowercase();
    (name.ends_with(".ts.net") && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'.')).then_some(name)
}

/// Every served address with what it leads to: ("pc.tail1234.ts.net:443", "http://127.0.0.1:4870").
fn served(serve: &str) -> Vec<(String, String)> {
    let said: Value = serde_json::from_str(serve).unwrap_or(Value::Null);
    let Some(web) = said.get("Web").and_then(Value::as_object) else { return Vec::new() };
    web.iter()
        .map(|(host, about)| {
            let to = about.get("Handlers").and_then(|h| h.get("/")).and_then(|h| h.get("Proxy")).and_then(Value::as_str).unwrap_or("");
            (host.clone(), to.trim_end_matches('/').to_string())
        })
        .collect()
}

fn port_of(host: &str) -> Option<u16> {
    host.rsplit_once(':')?.1.parse().ok()
}

/// What Lumo's page on `port` is behind.
pub fn target(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// The HTTPS port that already leads to Lumo's page on `port` (`tailscale serve status --json`).
pub fn served_on(serve: &str, port: u16) -> Option<u16> {
    let mine = [target(port), format!("http://localhost:{port}")];
    served(serve).into_iter().find(|(_, to)| mine.contains(to)).and_then(|(host, _)| port_of(&host))
}

/// An HTTPS port nothing is served on yet: another program's address is never taken over.
pub fn free_port(serve: &str) -> Option<u16> {
    let said: Value = serde_json::from_str(serve).unwrap_or(Value::Null);
    let tcp = said.get("TCP").and_then(Value::as_object);
    let taken: Vec<u16> = served(serve).iter().filter_map(|(host, _)| port_of(host)).chain(tcp.into_iter().flat_map(|t| t.keys().filter_map(|p| p.parse().ok()))).collect();
    HTTPS_PORTS.into_iter().find(|p| !taken.contains(p))
}

/// The address a device opens.
pub fn address(name: &str, https: u16) -> String {
    if https == 443 { format!("https://{name}") } else { format!("https://{name}:{https}") }
}

/// The page Tailscale asks the user to visit first, to turn HTTPS on for
/// their network: the only link of its answer that is Tailscale's own.
pub fn page_to_visit(answer: &str) -> Option<String> {
    let at = answer.find("https://login.tailscale.com/")?;
    Some(answer[at..].chars().take_while(|c| c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>')).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVE: &str = r#"{"TCP":{"443":{"HTTPS":true},"8443":{"HTTPS":true}},"Web":{
        "pc.tail1.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:8765"}}},
        "pc.tail1.ts.net:8443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:4870"}}}}}"#;

    #[test]
    fn this_pcs_name_is_read_while_tailscale_runs() {
        assert_eq!(own_name(r#"{"BackendState":"Running","Self":{"DNSName":"PC.tail1.ts.net."}}"#).as_deref(), Some("pc.tail1.ts.net"));
        assert_eq!(own_name(r#"{"BackendState":"NeedsLogin","Self":{"DNSName":""}}"#), None);
        assert_eq!(own_name(r#"{"BackendState":"Running","Self":{"DNSName":"a b.ts.net"}}"#), None);
        assert_eq!(own_name("Tailscale is stopped."), None);
    }

    #[test]
    fn another_programs_address_is_left_alone() {
        assert_eq!(served_on(SERVE, 4870), Some(8443));
        assert_eq!(served_on(SERVE, 4871), None);
        assert_eq!(free_port(SERVE), Some(10000));
        assert_eq!(free_port("{}"), Some(443));
        assert_eq!(free_port(r#"{"TCP":{"443":{"TCPForward":"127.0.0.1:22"}}}"#), Some(8443));
        assert_eq!(address("pc.tail1.ts.net", 443), "https://pc.tail1.ts.net");
        assert_eq!(address("pc.tail1.ts.net", 8443), "https://pc.tail1.ts.net:8443");
    }

    #[test]
    fn the_page_to_visit_is_tailscales() {
        let answer = "Serve is not enabled on your tailnet.\nTo enable, visit:\n\n         https://login.tailscale.com/f/serve?node=abc123\n\n";
        assert_eq!(page_to_visit(answer).as_deref(), Some("https://login.tailscale.com/f/serve?node=abc123"));
        assert_eq!(page_to_visit("see https://evil.com/"), None);
    }
}
