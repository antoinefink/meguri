// SPDX-License-Identifier: MIT
// Imported ONLY by DO initialization. No request, route, RPC or caller fields.
const review = 'Review the durable operator event; health is not proof. Keep admission closed until identities, enabled states and password state are reviewed; reopen needs a separate command. Track client recovery separately (L5/L6).';
const commands = new Set(['close', 'recover', 'reopen', 'invalid']);
const outcomes = new Set(['success', 'failure']);
const reasons = new Set(['completed', 'invalid_envelope', 'invalid_time', 'operation_failed', 'interrupted']);
const decoder = new TextDecoder('utf-8', { fatal: true });
function emit(e) {
  // Only a fixed projection reaches logs, even if an ABI integration is wrong.
  if (!(e.digest === null || typeof e.digest === 'string' && /^[A-Za-z0-9_-]{43}$/.test(e.digest))
    || !commands.has(e.command) || !outcomes.has(e.outcome) || !reasons.has(e.reason)
    || typeof e.replayed !== 'boolean') throw Error('operator result');
  console.info(JSON.stringify({ event: 'meguri_operator', digest: e.digest,
    command: e.command, outcome: e.outcome, reason: e.reason, replayed: e.replayed, review }));
  return e.outcome === 'success';
}
function completed(result, expected) {
  if (result.status !== 200 || result.kind !== 0 || result.bytes.length > 4096) throw Error('operator result');
  const value = JSON.parse(decoder.decode(result.bytes));
  if (!Array.isArray(value.events) || value.events.length > 1
    || expected !== undefined && value.events.length !== expected) throw Error('operator result');
  let success = true;
  for (const e of value.events) if (!emit(e)) success = false;
  return success;
}

/** ctx is the PRIVATE DO instance/context with constructor env and boundary(),
 * not a request context: ctx.env comes only from the provider. Run inside
 * blockConcurrencyWhile / the shared serialization gate before ALL admission.
 * runtime is the existing shared Engine session with synchronous publication.
 * A false return MUST fail initialization. Never return events in HTTP health.
 */
export async function initializeOperator(ctx, runtime) {
  try {
    const durable = async (command, fields = []) => {
      const result = runtime.run(command, fields, Date.now());
      // Constructor rejection resets the object. Confirm the atomic journal
      // publication before emitting its event or allowing initialization to fail.
      await ctx.ctx.storage.sync();
      return result;
    };
    // Reconcile interrupted proofs even after the temporary secret was deleted.
    // A prior interrupted event is diagnostic; the new command still gets its
    // own explicit result, and a missing secret leaves durable admission as-is.
    completed(await durable(42));
    let envelope = ctx.env.MEGURI_MAINTENANCE;
    if (envelope === undefined) return true;
    if (typeof envelope !== 'string' || new TextEncoder().encode(envelope).length > 4096) {
      emit({ digest: null, command: 'invalid', outcome: 'failure', reason: 'invalid_envelope', replayed: false });
      return false;
    }
    let result = await durable(40, [envelope]);
    envelope = undefined;
    if (result.status === 200 && result.kind === 3) {
      await ctx.boundary(); // actual storage I/O; no timer/synthetic time substitute
      result = await durable(41);
    }
    return completed(result, 1);
  } catch {
    // Never log a thrown exception, raw envelope, ABI bytes or auth/setup state.
    console.info(JSON.stringify({ event: 'meguri_operator', digest: null, command: 'invalid',
      outcome: 'failure', reason: 'unavailable', replayed: false, review }));
    return false;
  }
}
