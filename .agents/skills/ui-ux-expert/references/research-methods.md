# Research Methods

Choose the method from the question, not from habit.

## Question -> method

| Question | Method | Typical size |
|---|---|---|
| Who are our users and what do they do? | Interviews, contextual inquiry, diary study | 5-8 per segment |
| Is this flow usable? | Moderated usability test with tasks | 5 per round |
| Which design is better? | A/B test, preference test, or unmoderated variant test | depends on traffic |
| How do users group these things? | Open card sort | 15-30 |
| Does our navigation match their model? | Tree test | 20-50 |
| What is failing in production? | Analytics, funnel analysis, session replay, support tickets | full data |
| Can people even find this? | First-click test, search log analysis | 20-50 |
| Why did they abandon? | Post-task interviews, exit surveys | 5-10 |

## Interviews

- Ask about past behaviour and concrete stories, not hypotheticals: "Tell me about the last time you planned turn-ins."
- Never pitch the idea inside the question. No leading questions.
- Follow silence with "what happened next?", "why was that?"
- Capture verbatim quotes; separate observation from interpretation.
- Stop when new themes stop appearing (saturation), usually 5-8 for one audience.

## Usability tests

- Give realistic tasks with a goal, not instructions on how to click.
- Think-aloud, neutral prompts ("what are you thinking?"), never coach.
- Measure: task success, time on task, errors, help requests, and one qualitative note per task.
- Rate issues by severity = frequency x impact x persistence.
- 5 users find roughly the majority of problems in one round; fix and re-test rather than testing 20 people once.
- Test the competitors or the current version as a baseline when the absolute result would be meaningless.

## Surveys

- One question, one construct; no double-barrelled items.
- Avoid leading and socially desirable wording.
- Pilot with a few people before sending.
- Report n and who answered; a survey of the loudest users is not the user base.

## Analytics and experiments

- Define the success metric and the guardrail metric before shipping.
- Segment by character, skill level, or feature use; averages hide the failing segment.
- A/B needs enough traffic to detect the effect you care about; otherwise use qualitative methods.
- Correlate then explain: analytics says where, interviews say why.

## Synthesis

- Affinity map observations, not opinions.
- Write findings as: observation -> evidence (quote/count) -> severity -> recommendation.
- Journey map when the problem is cross-screen; a task map when it is one flow.
- Jobs-to-be-done framing: "when [situation], I want to [motivation], so I can [outcome]".
- Separate signal from noise: one annoyed user is a hypothesis; three across segments is a pattern.

## Bias traps

- Confirmation: seek disconfirming evidence.
- Recency and availability: the last ticket is not the base rate.
- Stakeholder proxy: your team is not the user.
- Leading tasks: "try to export" vs "you want a copy of your inventory - do it".
- Survivorship: interview users who churned too.

## Reporting

- Lead with the decision the findings support.
- Every finding: severity, evidence, affected users, recommendation, confidence.
- Show the method and limits (n, who, when) so the reader can judge.
- Kill weak findings rather than padding the list.

## When not to research

- You already have the answer in data or prior research: reuse it.
- The decision is cheap and reversible: ship, measure, iterate.
- You cannot act on the finding: don't ask.
