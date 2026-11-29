// Maps HTTP requests onto the service. Framework-free, so the same code runs
// in a Cloud Function, the local dev server and the tests.

import { ApiError, type Service } from "./service.ts";

export interface ApiRequest {
  method: string;
  /** Path below the function, e.g. `/v1/daily`. */
  path: string;
  query: Record<string, unknown>;
  /** Parsed JSON body, or anything else if the client sent rubbish. */
  body: unknown;
  ip: string;
}

export interface ApiResponse {
  status: number;
  body: Record<string, unknown>;
}

function field(body: unknown, name: string): unknown {
  return typeof body === "object" && body !== null ? (body as Record<string, unknown>)[name] : undefined;
}

/** A query value as a single string, or undefined if absent or repeated. */
function single(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

export async function handle(service: Service, request: ApiRequest): Promise<ApiResponse> {
  try {
    const route = `${request.method.toUpperCase()} ${request.path.replace(/\/+$/, "") || "/"}`;
    const { body, query, ip } = request;
    switch (route) {
      case "GET /v1/daily":
        return { status: 200, body: service.daily() };
      case "POST /v1/register":
        return { status: 201, body: await service.register(field(body, "name"), ip) };
      case "POST /v1/recover":
        return { status: 200, body: await service.recover(field(body, "name"), field(body, "recoveryCode"), ip) };
      case "POST /v1/recovery-code":
        return { status: 200, body: await service.newRecoveryCode(field(body, "key")) };
      case "POST /v1/submit":
        return {
          status: 200,
          body: await service.submit(field(body, "key"), field(body, "date"), field(body, "replay")),
        };
      case "GET /v1/top":
        return {
          status: 200,
          body: await service.top(single(query.board), single(query.date), single(query.limit), single(query.name)),
        };
      default:
        return { status: 404, body: { error: "not_found", message: "no such endpoint" } };
    }
  } catch (error) {
    if (error instanceof ApiError) {
      return { status: error.status, body: { error: error.code, message: error.message } };
    }
    console.error("unexpected error", error);
    return { status: 500, body: { error: "internal", message: "something went wrong on the server" } };
  }
}
