---------------------------- MODULE PermissionGate ----------------------------
(* Abstract model of the daemon permission gate (`permission-reply-v1`).
   One agent run, one notice, bounded event clock.  The executable
   implementation is checked against the same rules by
   `crates/daemon/src/relay/gate_properties.rs`. *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Keys, Requests, Notice, MaxTick

ASSUME Notice # <<>> /\ MaxTick > 0

VARIABLES tick, open, last, conflict, lastInput, used, reserved, seen,
          saved, answers

vars == <<tick, open, last, conflict, lastInput, used, reserved, seen,
          saved, answers>>

Prompt == [key : Keys, seq : Nat, truncated : BOOLEAN]
Answer == [seq : Nat, lastAt : Nat, inputAt : Nat,
           allow : BOOLEAN, truncated : BOOLEAN, conflict : BOOLEAN]

RequestSeen(r) == \E k \in Keys : <<r, k>> \in seen
RequestSeenAs(r, k) == <<r, k>> \in seen

RECURSIVE RemoveKey(_, _)
RemoveKey(seq, k) ==
  IF seq = << >> THEN << >>
  ELSE IF Head(seq).key = k THEN Tail(seq)
  ELSE <<Head(seq)>> \o RemoveKey(Tail(seq), k)

Init ==
  /\ tick = 0
  /\ open = << >>
  /\ last = 0
  /\ conflict = FALSE
  /\ lastInput = 0
  /\ used = {}
  /\ reserved = FALSE
  /\ seen = {}
  /\ saved = [key |-> CHOOSE k \in Keys : TRUE, seq |-> 0, truncated |-> FALSE]
  /\ answers = {}

(* A permission prompt opened.  An exact duplicate request is a stutter and
   is not a separate action.  A seen request with another key is a conflict
   and opens nothing. *)
Open(k, r, fresh, trunc) ==
  /\ ~RequestSeenAs(r, k)
  /\ tick < MaxTick
  /\ tick' = tick + 1
  /\ last' = tick + 1
  /\ reserved' = FALSE
  /\ seen' = IF RequestSeen(r) THEN seen ELSE seen \cup {<<r, k>>}
  /\ conflict' = (conflict \/ (RequestSeen(r) /\ ~RequestSeenAs(r, k)))
  /\ open' = IF fresh /\ ~RequestSeen(r)
               THEN Append(open, [key |-> k, seq |-> tick + 1, truncated |-> trunc])
               ELSE open
  /\ UNCHANGED <<lastInput, used, saved, answers>>

Close(k) ==
  /\ \E i \in 1..Len(open) : open[i].key = k
  /\ tick < MaxTick
  /\ tick' = tick + 1
  /\ last' = tick + 1
  /\ reserved' = FALSE
  /\ open' = RemoveKey(open, k)
  /\ conflict' = IF open' = << >> THEN FALSE ELSE conflict
  /\ UNCHANGED <<lastInput, used, seen, saved, answers>>

(* Stop, PromptSubmit, Interrupt, StopFailure, SessionEnd or a root
   Completed/Failed/Stopped event: no prompt stays open. *)
Clear ==
  /\ tick < MaxTick
  /\ tick' = tick + 1
  /\ last' = tick + 1
  /\ reserved' = FALSE
  /\ open' = << >>
  /\ conflict' = FALSE
  /\ seen' = {}
  /\ UNCHANGED <<lastInput, used, saved, answers>>

(* Any other hook event: newer than the open prompt, so it makes it stale. *)
Event ==
  /\ tick < MaxTick
  /\ tick' = tick + 1
  /\ last' = tick + 1
  /\ reserved' = FALSE
  /\ UNCHANGED <<open, conflict, lastInput, used, seen, saved, answers>>

(* PTY input of the session: its clock tick is newer than any open prompt. *)
Input ==
  /\ tick < MaxTick
  /\ tick' = tick + 1
  /\ lastInput' = tick + 1
  /\ UNCHANGED <<open, last, conflict, used, reserved, seen, saved, answers>>

CanAnswer ==
  /\ Len(open) = 1
  /\ conflict = FALSE
  /\ last = Head(open).seq
  /\ lastInput < Head(open).seq
  /\ Notice \notin used

(* The phone answers.  All answer rules are guards of this one action. *)
Take(allow) ==
  /\ CanAnswer
  /\ allow => ~Head(open).truncated
  /\ used' = used \cup {Notice}
  /\ saved' = Head(open)
  /\ answers' = answers \cup {[
       seq |-> Head(open).seq,
       lastAt |-> last,
       inputAt |-> lastInput,
       allow |-> allow,
       truncated |-> Head(open).truncated,
       conflict |-> conflict]}
  /\ open' = << >>
  /\ conflict' = FALSE
  /\ reserved' = TRUE
  /\ UNCHANGED <<tick, last, lastInput, seen>>

Rollback ==
  /\ reserved
  /\ open' = <<saved>>
  /\ reserved' = FALSE
  /\ used' = used \ {Notice}
  /\ UNCHANGED <<tick, last, conflict, lastInput, seen, saved, answers>>

Finish ==
  /\ reserved
  /\ reserved' = FALSE
  /\ UNCHANGED <<tick, open, last, conflict, lastInput, used, seen, saved,
                  answers>>

Done ==
  /\ tick = MaxTick
  /\ UNCHANGED vars

Next ==
  \/ \E k \in Keys, r \in Requests, fresh \in BOOLEAN, trunc \in BOOLEAN :
       Open(k, r, fresh, trunc)
  \/ \E k \in Keys : Close(k)
  \/ Clear
  \/ Event
  \/ Input
  \/ \E allow \in BOOLEAN : Take(allow)
  \/ Rollback
  \/ Finish
  \/ Done

Spec == Init /\ [][Next]_vars

TypeOK ==
  /\ open \in Seq(Prompt)
  /\ answers \subseteq Answer
  /\ used \subseteq {Notice}
  /\ seen \subseteq Requests \X Keys
  /\ saved \in Prompt

(* Every recorded answer was allowed by the gate's rules at that moment:
   one fresh prompt, no conflict, no input since the prompt, and Allow never
   for a truncated summary. *)
AnswerRules ==
  \A a \in answers :
    /\ a.lastAt = a.seq
    /\ a.inputAt < a.seq
    /\ a.conflict = FALSE
    /\ (a.allow => ~a.truncated)

Safe ==
  /\ tick <= MaxTick
  /\ last <= tick
  /\ lastInput <= tick
  /\ reserved => open = << >>
  /\ \A i \in 1..Len(open) : open[i].seq <= last
  /\ AnswerRules

THEOREM Spec => []Safe
=============================================================================
