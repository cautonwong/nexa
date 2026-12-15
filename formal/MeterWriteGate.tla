---- MODULE MeterWriteGate ----
EXTENDS Naturals, FiniteSets

CONSTANTS MaxReqId
VARIABLES conn, pendingReq, approvedReq, executedCount, consumedReqs

vars == <<conn, pendingReq, approvedReq, executedCount, consumedReqs>>

TypeOK ==
    /\ conn \in {"Disconnected", "Connected"}
    /\ pendingReq \in 0..MaxReqId
    /\ approvedReq \in 0..MaxReqId
    /\ executedCount \in 0..MaxReqId
    /\ consumedReqs \subseteq 1..MaxReqId

Init ==
    /\ conn = "Disconnected"
    /\ pendingReq = 0
    /\ approvedReq = 0
    /\ executedCount = 0
    /\ consumedReqs = {}

Connect ==
    /\ conn = "Disconnected"
    /\ conn' = "Connected"
    /\ UNCHANGED <<pendingReq, approvedReq, executedCount, consumedReqs>>

RequestCalibrationWrite(id) ==
    /\ conn = "Connected"
    /\ id \in 1..MaxReqId
    /\ id \notin consumedReqs
    /\ pendingReq = 0
    /\ approvedReq = 0
    /\ pendingReq' = id
    /\ UNCHANGED <<conn, approvedReq, executedCount, consumedReqs>>

OperatorApprove ==
    /\ conn = "Connected"
    /\ pendingReq > 0
    /\ approvedReq' = pendingReq
    /\ pendingReq' = 0
    /\ UNCHANGED <<conn, executedCount, consumedReqs>>

OperatorDeny ==
    /\ pendingReq > 0
    /\ pendingReq' = 0
    /\ UNCHANGED <<conn, approvedReq, executedCount, consumedReqs>>

ExecuteWrite ==
    /\ conn = "Connected"
    /\ approvedReq > 0
    /\ approvedReq \notin consumedReqs
    /\ executedCount < MaxReqId
    /\ consumedReqs' = consumedReqs \cup {approvedReq}
    /\ executedCount' = executedCount + 1
    /\ approvedReq' = 0
    /\ UNCHANGED <<conn, pendingReq>>

Disconnect ==
    /\ conn = "Connected"
    /\ conn' = "Disconnected"
    /\ pendingReq' = 0
    /\ approvedReq' = 0
    /\ UNCHANGED <<executedCount, consumedReqs>>

Next ==
    \/ Connect
    \/ (\E id \in 1..MaxReqId: RequestCalibrationWrite(id))
    \/ OperatorApprove
    \/ OperatorDeny
    \/ ExecuteWrite
    \/ Disconnect

Spec == Init /\ [][Next]_vars

NoWriteWhileDisconnected == (conn = "Disconnected") => (pendingReq = 0 /\ approvedReq = 0)
ApprovedNeverReused == (approvedReq > 0) => (approvedReq \notin consumedReqs)
ExecutedMatchesConsumed == executedCount = Cardinality(consumedReqs)
====
