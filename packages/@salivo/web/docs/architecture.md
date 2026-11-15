# @salivo/web Architecture

`@salivo/web` uses a layered HTTP pipeline:
1. Listener Thread Pool
2. Middleware Router Pipeline
3. Route Matcher (`/path/:param`)
4. Async Handler Execution
