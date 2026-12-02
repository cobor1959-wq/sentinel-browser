---
name: explain-a-github-repo
description: Answer questions about the code of a public GitHub repository the person links or names (github.com/owner/name or owner/name): what it does, how it works, where something is.
tools: [github_repo, github_find, github_files, github_read, create, finish]
---
# Explain a GitHub repository

## Read
1. github_repo with the link exactly as the person gave it. Its README and top level say what the project is.
2. To find the code the question is about: github_find with one word from the question (a feature, type or file name such as auth, router, config). If it finds nothing, github_files on the likely folder (src, lib, app, cmd, crates, packages).
3. github_read the two or three files that answer the question. A long file comes 200 lines at a time; read on with from_line only when the answer needs it.
4. Never web_fetch github.com pages and never search the web for the repository's own code: the github tools read it directly.
- A link to one file (…/blob/…) is the subject: github_read it first.
- Read only; nothing is run, cloned or changed.

## Result
Keep it small: the answer is read on a canvas, and a long result does not fit one turn.
- Read at most six files, then answer. Answer from the code you read, never from memory of a similar project; name the files you rely on with their paths.
- "What is this" or "how is it built": one **diagram**: nodes {id, name (at most 28 characters, as the code names it), kind (service for code, store, queue, external, client)} and edges {from, to, label}, at most ten nodes.
- About one piece of code: one **code** object: language (javascript, typescript, python, rust, go, …), text (an exact excerpt of at most 25 lines, never invented or tidied), notes [{from, to, text}] on the lines that matter.
- Then the **reply** and finish in the same turn: a headline that answers in plain words and one to three sentences with the one thing a reader would miss.
- If GitHub refuses (private repository, not found, hourly limit), say so in the reply and finish.

## Follow-ups
- "Go deeper into X": github_find X, github_read it, and revise the same objects.
