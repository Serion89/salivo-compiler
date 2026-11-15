# @salivo/web

Official high-performance web framework for the Salivo Programming Language.

## Features
- Express/Axum-style HTTP Server Abstraction
- Dynamic Route Parameters (`/users/:id`)
- Composability & Middleware Stack
- Cookie & Session Management
- JSON & Static File Serving
- Built-in Logging & Observability Integration

## Quick Start
```salivo
module main;

><salivo_web;

func main() -> int {
    salivo_web.get("/users");
    salivo_web.listen(8080);
    return 0;
}
```
