import type { ModuleId } from "./modules";

export type Route =
  | { kind: "dashboard" }
  | { kind: "imports" }
  | { kind: "audit" }
  | { kind: "settings" }
  | { kind: "module"; id: ModuleId };

export function routeKey(route: Route): string {
  return route.kind === "module" ? `module:${route.id}` : route.kind;
}
