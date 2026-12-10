# AGENTS.md

## Commits

Follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/):
one line, `type(scope)?: description` in lowercase English imperative, e.g.
`feat: add a hero intro`, `fix(hero): hide the cursor sooner`,
`docs: update the readme`. Use `!` after the type for breaking changes.

## Versioning

Follow [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html):
`MAJOR.MINOR.PATCH`. Bump MAJOR for breaking changes, MINOR for new features
and PATCH for bug fixes. Commit types map to the bump: `feat` → MINOR,
`fix` → PATCH, `!` → MAJOR. While the version is `0.x`, breaking changes
bump MINOR instead.

## Releases

Start releases, but never monitor, poll, watch or wait for the GitHub Actions
release workflow. Once the release script has pushed the version commit and
tag, report that the release was triggered and provide the Actions URL.

## Website deployment

Pushing to `main` automatically triggers the website's production deployment.
Do not run an additional manual deployment (for example, `vercel deploy`) and
do not monitor, poll, watch or wait for the deployment.
