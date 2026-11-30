# Working in this repository

Read and follow `AGENTS.md` and `CONTRIBUTING.md`. The points below come first and are not optional.

## Before the first commit

Commit as the account you push with, never under another name:

```sh
who=$(gh api user --jq '"\(.login) \(.id)"') && [ -n "$who" ] &&
  git config user.name "${who% *}" &&
  git config user.email "${who#* }+${who% *}@users.noreply.github.com"
```

If `gh` cannot answer, nothing is changed: find out why before committing. `gh` must be signed in
as the account that pushes; if git pushes with another account (an SSH key, say), sign `gh` in as
that one first.

Check it after the first commit with `git log -1 --format='%an <%ae>'`. A commit with another author
puts that author on `main` as a co-author when the pull request is squashed.

## Commit, pull request and merge messages

- No `Co-Authored-By:` or `Co-authored-by:` trailer, no session link, no "generated with" footer.
- Merge with your own message, so nothing else is copied into `main`:

  ```sh
  gh pr merge <number> --squash --subject "<title> (#<number>)" --body "<what changed>, then Closes #<issue>"
  ```

- Read the message once more for the lines above before you run the merge.

## Commits that already have another author

Before opening or merging a pull request, check its commits with
`git log origin/main..HEAD --format='%an <%ae>%n%b'`. If one has another author or a trailer from the
list above, make a new commit with the same changes on a fresh branch from `main` and open the pull
request from that branch. Do not force-push.
