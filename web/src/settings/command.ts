/**
 * What an owner runs on the computer for the collector. The credential is never in it: the program asks for
 * it, so that it gets neither into the history of the shell nor into the list of processes, and the command
 * can be shown again at any time.
 *
 * The scripts are in `scripts/`, the options in `crates/collector/src/service/options.rs`.
 */

export type System = 'linux' | 'macos' | 'windows';

const RELEASES = 'https://github.com/Bokjan/Nichikon/releases/latest/download';

/** Downloads the collector and installs it, to send to this server. */
export function installCommand(system: System, origin: string): string {
  const insecure = isOpenHttp(origin) ? ' --allow-insecure-server' : '';
  return script(system, ` --server-url '${origin}'${insecure}`);
}

/** The same without settings, which keeps those that there are. */
export const updateCommand = (system: System) => script(system, '');

function script(system: System, options: string): string {
  if (system === 'windows') {
    return `& ([scriptblock]::Create((irm ${RELEASES}/install.ps1)))${options}`;
  }
  // Nothing but https, also after a redirect. zsh needs the quotation marks.
  return `curl --proto '=https' -fsSL ${RELEASES}/install.sh | sh${options && ` -s --${options}`}`;
}

/** Runs the installed program. */
export function collectorCommand(system: System, action: string): string {
  // By its whole path, because not every system finds it otherwise.
  return `${PROGRAM[system]} ${action}`;
}

const PROGRAM: Record<System, string> = {
  linux: 'sudo /usr/local/bin/nichikon-collector',
  macos: "sudo '/Library/Application Support/Nichikon Collector/nichikon-collector'",
  windows: '& "$env:ProgramFiles\\Nichikon Collector\\nichikon-collector.exe"',
};

/** Whether this address only leads here on this computer. The collector has the same rule. */
export function isLoopback(origin: string): boolean {
  const { hostname } = new URL(origin);
  return hostname === 'localhost' || hostname === '[::1]' || /^127(\.\d+){3}$/.test(hostname);
}

/** Whether everybody on the way could read the credential. The collector refuses that unless told. */
export function isOpenHttp(origin: string): boolean {
  return new URL(origin).protocol === 'http:' && !isLoopback(origin);
}
