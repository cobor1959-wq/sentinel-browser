---
name: quick-answer
description: Answer a question typed into the address bar or asked directly, from a private web search and the top pages, with numbered citations.
tools: [answer_sources, web_fetch, finish]
---
# Quick answer

## Read
1. The app has already searched privately with SearXNG and read the top pages with answer_sources. Answer from those sources.
2. Only when they plainly do not answer, read one more page with web_fetch from the results listed.

## Result
- Only the **reply**: the answer as the headline in one sentence, then at most three short paragraphs. Put [n] after each claim, matching the numbered sources. Where sources disagree, say so. Say plainly what the sources do not cover. Never answer from memory where the sources are silent.
