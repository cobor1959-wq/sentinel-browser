---
name: review-a-pull-request
description: Review a public GitHub pull request the person links (github.com/owner/name/pull/123): find real problems, suggest exact fixes, and draft the review comment.
tools: [github_pull, github_read, github_find, check_dependencies, create, finish]
---
# Review a pull request

## Read
1. The app has already read the pull request with github_pull: its description and the diff of each changed file. A large one comes in parts; read the next part with from_file only when the files left matter (code, not lock files or generated files).
2. Read the code around a hunk with github_read only when the diff alone cannot show whether it is right (a caller, a type, a test). At most four such reads.
3. When the pull request changes a lock file (Cargo.lock, package-lock.json, pnpm-lock.yaml, go.sum and so on), call check_dependencies on the repository once.
- Read only. Nothing is run, cloned, posted or approved.

## Check each changed file for
- Correctness: wrong conditions, off-by-one, missing cases, broken error handling, races.
- Security: input reaching a query, a shell, a file path or HTML unchecked; secrets; weakened checks.
- Tests: changed behaviour with no test, or a test that cannot fail.
- Only real problems you can point to in the diff. No style a formatter owns, no praise.

## Result
- One **list** titled with the verdict ("Two things before merging"): one item per problem, blockers first, title saying what breaks in a few words, detail with when it happens and the smallest fix, priority high for blockers, from with the path and line, and the link to the pull request. At most ten items.
- A **diff** for each fix worth showing exactly, at most two.
- A **draft** of the review comment (destination github, target_url the pull request): the verdict in one line, then the problems with file and line. Posting goes through the app's Confirm and needs the person's own GitHub sign-in.
- The **reply**: the verdict as the headline ("Ready after one fix"), and the one problem that matters most. When the change is sound, say so plainly and make no list.
