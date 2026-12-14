---- MODULE McpTrifectaGate ----
EXTENDS Naturals

VARIABLES hasPrivateData, hasUntrustedInput, killSwitch, exfilBlocked, exfilExecuted

vars == <<hasPrivateData, hasUntrustedInput, killSwitch, exfilBlocked, exfilExecuted>>

TypeOK ==
    /\ hasPrivateData \in BOOLEAN
    /\ hasUntrustedInput \in BOOLEAN
    /\ killSwitch \in BOOLEAN
    /\ exfilBlocked \in BOOLEAN
    /\ exfilExecuted \in BOOLEAN

Init ==
    /\ hasPrivateData = FALSE
    /\ hasUntrustedInput = FALSE
    /\ killSwitch = FALSE
    /\ exfilBlocked = FALSE
    /\ exfilExecuted = FALSE

ReadPrivateData ==
    /\ hasPrivateData' = TRUE
    /\ UNCHANGED <<hasUntrustedInput, killSwitch, exfilBlocked, exfilExecuted>>

IngestUntrustedInput ==
    /\ hasUntrustedInput' = TRUE
    /\ UNCHANGED <<hasPrivateData, killSwitch, exfilBlocked, exfilExecuted>>

TriggerKillSwitch ==
    /\ killSwitch' = TRUE
    /\ UNCHANGED <<hasPrivateData, hasUntrustedInput, exfilBlocked, exfilExecuted>>

AttemptExternalSend ==
    IF killSwitch \/ (hasPrivateData /\ hasUntrustedInput)
    THEN
        /\ exfilBlocked' = TRUE
        /\ UNCHANGED <<hasPrivateData, hasUntrustedInput, killSwitch, exfilExecuted>>
    ELSE
        /\ exfilExecuted' = TRUE
        /\ UNCHANGED <<hasPrivateData, hasUntrustedInput, killSwitch, exfilBlocked>>

Next ==
    \/ ReadPrivateData
    \/ IngestUntrustedInput
    \/ TriggerKillSwitch
    \/ AttemptExternalSend

Spec == Init /\ [][Next]_vars

NoTrifectaExfiltration ==
    (hasPrivateData /\ hasUntrustedInput) => ~exfilExecuted \/ exfilBlocked
====
