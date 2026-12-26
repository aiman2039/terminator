//! OpenCode plugin source. Its bound session emits lifecycle events to the helper.
use super::*;

pub(crate) fn opencode_plugin(helper: &Path) -> String {
    let helper = json!(helper.to_string_lossy()).to_string();
    format!(
        r"// {MARKER}
import {{ spawn }} from 'node:child_process';
import {{ randomUUID }} from 'node:crypto';
import {{ closeSync, openSync, readFileSync, unlinkSync, writeSync }} from 'node:fs';
import {{ tmpdir }} from 'node:os';
import {{ join }} from 'node:path';
const TYPES = ['session.created','session.status','session.idle','session.error','session.deleted','session.execution.started','session.execution.succeeded','session.execution.failed','session.execution.interrupted','permission.asked','permission.replied','permission.v2.asked','permission.v2.replied','question.asked','question.replied','question.rejected','question.cancelled','question.v2.asked','question.v2.replied','question.v2.rejected','question.v2.cancelled','form.created','form.replied','form.cancelled'];
const STATE = (globalThis[Symbol.for('terminator.opencode')] ??= {{ started: false, leader: false }});
function lockPath() {{
  const session = String(process.env.TERMINATOR_SESSION_ID).replace(/[^A-Za-z0-9._-]/g, '_');
  return join(tmpdir(), 'terminator-opencode-' + session + '.lock');
}}
function alive(pid) {{
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {{ process.kill(pid, 0); return true; }} catch (error) {{ return error.code === 'EPERM'; }}
}}
// Several OpenCode processes can load this plugin in one terminal and all
// hear the same events. One leader lock file keeps one emitter per terminal.
function lead() {{
  if (STATE.leader) return true;
  const path = lockPath();
  for (let attempt = 0; attempt < 2; attempt++) {{
    try {{
      const fd = openSync(path, 'wx', 0o600);
      writeSync(fd, String(process.pid));
      closeSync(fd);
      STATE.leader = true;
      process.once('exit', () => {{ try {{ unlinkSync(path); }} catch {{}} }});
      return true;
    }} catch (error) {{
      if (error.code !== 'EEXIST') return false;
      let pid = 0;
      try {{ pid = Number(readFileSync(path, 'utf8').trim()); }} catch {{}}
      if (pid && pid !== process.pid && alive(pid)) return false;
      try {{ unlinkSync(path); }} catch {{}}
    }}
  }}
  return false;
}}
function bind() {{
  if (!process.env.TERMINATOR_SESSION_ID || STATE.started) return null;
  STATE.started = true;
  return {{ invocation: randomUUID(), seq: {{ n: 0 }} }};
}}
function emit(invocation, seq, event) {{
  const type = event && event.type;
  if (!TYPES.includes(type) || !lead()) return;
  const payload = {{...event, terminator_invocation: invocation, terminator_sequence: ++seq.n, terminator_event: randomUUID()}};
  const child = spawn({helper}, ['event','opencode'], {{stdio:['pipe','ignore','ignore'], env:process.env}});
  child.on('error', () => {{}}); child.stdin.on('error', () => {{}});
  child.stdin.end(JSON.stringify(payload));
  const timer = setTimeout(() => child.kill(), 1800); timer.unref(); child.on('exit', () => clearTimeout(timer));
}}
async function server() {{
  const s = bind();
  if (!s) return {{}};
  return {{ event: async ({{ event }}) => emit(s.invocation, s.seq, event) }};
}}
export const Terminator = server;
export default {{
  id: 'terminator',
  server,
  async setup(ctx) {{
    const s = bind();
    if (!s) return;
    const c = new AbortController();
    void (async () => {{
      for await (const event of ctx.event.subscribe({{ signal: c.signal }})) emit(s.invocation, s.seq, event);
    }})();
    return () => c.abort();
  }},
}};
"
    )
}
