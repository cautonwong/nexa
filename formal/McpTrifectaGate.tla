---- MODULE McpTrifectaGate ----
EXTENDS Naturals

VARIABLES hasPrivateData, hasUntrustedInput, killSwitch, exfilBlocked, exfilExecuted, exfilExecutedUnderTrifecta

vars == <<hasPrivateData, hasUntrustedInput, killSwitch, exfilBlocked, exfilExecuted, exfilExecutedUnderTrifecta>>

TypeOK ==
    /\ hasPrivateData \in BOOLEAN
    /\ hasUntrustedInput \in BOOLEAN
    /\ killSwitch \in BOOLEAN
    /\ exfilBlocked \in BOOLEAN
    /\ exfilExecuted \in BOOLEAN
    /\ exfilExecutedUnderTrifecta \in BOOLEAN

Init ==
    /\ hasPrivateData = FALSE
    /\ hasUntrustedInput = FALSE
    /\ killSwitch = FALSE
    /\ exfilBlocked = FALSE
    /\ exfilExecuted = FALSE
    /\ exfilExecutedUnderTrifecta = FALSE

ReadPrivateData ==
    /\ hasPrivateData' = TRUE
    /\ UNCHANGED <<hasUntrustedInput, killSwitch, exfilBlocked, exfilExecuted, exfilExecutedUnderTrifecta>>

IngestUntrustedInput ==
    /\ hasUntrustedInput' = TRUE
    /\ UNCHANGED <<hasPrivateData, killSwitch, exfilBlocked, exfilExecuted, exfilExecutedUnderTrifecta>>

TriggerKillSwitch ==
    /\ killSwitch' = TRUE
    /\ UNCHANGED <<hasPrivateData, hasUntrustedInput, exfilBlocked, exfilExecuted, exfilExecutedUnderTrifecta>>

AttemptExternalSend ==
    IF killSwitch \/ (hasPrivateData /\ hasUntrustedInput)
    THEN
        /\ exfilBlocked' = TRUE
        /\ UNCHANGED <<hasPrivateData, hasUntrustedInput, killSwitch, exfilExecuted, exfilExecutedUnderTrifecta>>
    ELSE
        /\ exfilExecuted' = TRUE
        /\ exfilExecutedUnderTrifecta' = (exfilExecutedUnderTrifecta \/ (hasPrivateData /\ hasUntrustedInput))
        /\ UNCHANGED <<hasPrivateData, hasUntrustedInput, killSwitch, exfilBlocked>>

Next ==
    \/ ReadPrivateData
    \/ IngestUntrustedInput
    \/ TriggerKillSwitch
    \/ AttemptExternalSend

Spec == Init /\ [][Next]_vars

NoTrifectaExfiltration ==
    ~exfilExecutedUnderTrifecta
====
