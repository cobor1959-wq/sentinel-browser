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
- Answer from the code you read, never from memory of a similar project. Name each file you rely on with its path and line numbers.
- When the question is "what is this" or "how is it built": one **diagram** of the main modules, left to right in the order data moves, named as the code names them, at most twelve nodes.
- When the question is about one piece of code: at most three **code** objects, each an exact excerpt of at most forty lines titled with the path and symbol, with a plain note on the lines that matter. Never an invented or tidied line.
- The **reply**: a headline that answers in plain words, then one to three sentences with the one thing a reader would miss.
- If GitHub refuses (private repository, not found, hourly limit), say so in one sentence and stop.

## Follow-ups
- "Go deeper into X": github_find X, github_read it, and revise the same objects.
