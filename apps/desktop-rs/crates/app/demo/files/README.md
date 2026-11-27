# Shop

The shop's **back office**, its API and the nightly *report*.

## Run it

```sh
docker compose up -d
npm --prefix web run dev
```

| Part | Where | Port |
| --- | --- | --- |
| Back office | `web/` | 3001 |
| API | `api/` | 8081 |

- Orders are kept **90 days**.
- See the [deployment notes](https://example.com/shop/deploy) before a release.

> The worker retries a failed job four times, then gives up.
