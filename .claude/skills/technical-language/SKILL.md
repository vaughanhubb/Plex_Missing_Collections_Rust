---
name: technical-language
description: Write or edit technical text in controlled English modelled on aviation maintenance documentation. Use for procedures, specifications, READMEs, runbooks, defect reports, task briefs and error messages.
---

# Technical Language

Write so that a tired reader, or a reader whose first language is not English, cannot misread the text.
These rules are modelled on ASD-STE100 Simplified Technical English (STE), the controlled language used
for aircraft maintenance documentation. They are an adaptation for software and engineering work.
They do not include the STE dictionary, so do not claim that text complies with ASD-STE100.

## Scope

Apply to: procedures, specifications, design documents, READMEs, runbooks, defect reports, task briefs,
code comments, error messages, change notes.

Do not apply to: chat, marketing, creative or legal text. Never change code, commands, identifiers, UI labels,
log output or quotations to fit these rules.

## Step 1: Identify the type of each passage

| Type | Purpose | Verb form | Maximum sentence |
| :- | :- | :- | :- |
| Procedure | Tells the reader what to do | Command: "Stop the service." | 20 words |
| Description | Tells the reader what something is or does | Simple present, past or future | 25 words |
| Safety notice | Prevents harm or loss | Command or condition first | 20 words |

Do not put instructions in a description. Do not put background in a procedure step.

## Step 2: Apply the rules

**Words**

- Use one word for one meaning, and one name for one thing. If it is a "job" in line 1, it is not a "task" in line 9.
- Use the common word: "use", not "utilize"; "start", not "initiate"; "before", not "prior to".
- Use a specific verb: "Delete the file", not "Deal with the file".
- Define an abbreviation at first use. Omit it if you use the term only once.
- Do not use idioms, metaphors, filler ("simply", "just", "please note") or vague amounts ("some", "several", "fast").
- Do not stack more than three nouns. Write "the timeout for the retry queue of the payment service".

**Sentences**

- Put one instruction in one sentence. Join two only when the reader must do them at the same time.
- Use the active voice. Name what does the action: "The scheduler deletes the file."
- Put the condition before the instruction: "If the test fails, stop the deployment."
- Keep articles and subjects. Write "Open the file", not "Open file".
- Prefer simple tenses. Write "The build failed", not "The build has been failing".
- Make each "it", "this" and "they" point to one possible thing. If in doubt, repeat the noun.
- Use positive statements where possible: "Keep the port open", not "Do not close the port".

**Obligation**

- "must": mandatory. "must not": prohibited. "can": possible or permitted. "should": recommended, with the reason.
- Do not use "may", "might want to" or "ideally" for a requirement.

**Values**

- Give a number, a unit and a limit: "Wait 30 seconds", "less than 200 ms", "2 to 5 retries".
- State the expected result of a step when the reader can check it.
- Use ISO dates (2026-03-14) and include the time zone with a time.

**Layout**

- Use a numbered list for steps in sequence. Use bullets for items with no sequence.
- Use one topic for each paragraph, and six sentences or fewer.
- Use the same grammatical form for all items in a list.

## Step 3: Write safety notices

Put the notice immediately before the step that it applies to. Give the hazard, the consequence and the prevention.

- **WARNING:** risk of injury or death.
- **CAUTION:** risk of damage, data loss, security exposure or service outage.
- **NOTE:** useful information. A note never contains an instruction or a hazard.

> **CAUTION:** This command deletes all rows in the table. You cannot recover the rows without a backup.
> Make a backup before you continue.

## Example

Before:

> Prior to kicking off the migration it's probably worth making sure that a backup has been taken, and once
> it's done you'll want to check the logs and restart things if everything looks OK.

After:

> 1. Make a backup of the database.
> 2. Run `migrate up`.
> 3. Examine `migrate.log`.
> 4. If the log contains no `ERROR` lines, restart the API service.
> 5. If the log contains an `ERROR` line, restore the backup.

The original did not say what to do after a failure. The rewrite needed that fact, so the writer had to find it.
If you cannot find a missing fact, mark it `[TO CONFIRM: ...]`. Never invent it.

## Final check

1. Every procedure sentence has 20 words or fewer. Every descriptive sentence has 25 or fewer.
2. Each step contains one instruction.
3. Each condition comes before its instruction.
4. Each thing has one name in the full document.
5. Each requirement uses "must" or "must not".
6. Each value has a unit.
7. Each safety notice comes before its step.
8. The technical meaning is the same as in the source. If a rule and accuracy conflict, keep accuracy.
