# Per-Server connection limit

Each Server has a **Connection Limit**: the maximum number of NNTP connections pan-rs opens to that Server at the same time. The value is a positive integer. The default is 4. Users change it in the Server settings and in `config.toml`.

## Behavior

The Network layer gives each Server a semaphore with as many permits as its Connection Limit. Every connection task takes a permit before it connects. This covers header fetch, article fetch, posting, NZB download, and PAR2 download. The task returns the permit when it closes the connection. A task that waits for a permit is queued, not connected. Cancel or Stop cancels the wait and closes active connections. The GUI shows the limit and the number of active connections for each Server.

## Considered Options

- **No limit**: a large task list can open many connections and hit the provider limit.
- **Fixed limit**: users cannot match it to their Server plan.
- **Global limit only**: two Servers would share one pool and one slow Server could block the other.

## Consequences

The Core config stores the Connection Limit for each Server. No code hard-codes a provider maximum such as 60. The limit is checked when config loads (at least 1). No global limit is part of the first release.
