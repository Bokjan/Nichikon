/**
 * The command that runs a collector for a home and sends to this server.
 *
 * It asks for the credential instead of containing it. So the secret gets neither into the history of the
 * shell nor into the list of processes, and the command can be shown again at any time. All of it is one
 * line in parentheses: with several, the shell would take the second one for the answer to the question.
 *
 * `crates/collector/src/config.rs` has the options.
 */
export function collectorCommand(origin: string, siteId: number): string {
  const insecure = isOpenHttp(origin) ? ' --allow-insecure-server' : '';
  return (
    `(printf '認証情報: '; read -rs COLLECTOR_TOKEN; echo; export COLLECTOR_TOKEN; ` +
    `cargo run --release -p nichikon-collector -- --server-url '${origin}'${insecure} ` +
    `--data-dir "$HOME/${dataDir(siteId)}")`
  );
}

/** Where the command keeps the data, in the home directory. One for each home. */
export const dataDir = (siteId: number) => `nichikon-collector/${siteId}`;

/** Whether this address only leads here on this computer. The collector has the same rule. */
export function isLoopback(origin: string): boolean {
  const { hostname } = new URL(origin);
  return hostname === 'localhost' || hostname === '[::1]' || /^127(\.\d+){3}$/.test(hostname);
}

/** Whether everybody on the way could read the credential. The collector refuses that unless told. */
export function isOpenHttp(origin: string): boolean {
  return new URL(origin).protocol === 'http:' && !isLoopback(origin);
}
