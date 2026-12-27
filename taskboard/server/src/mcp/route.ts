import { StreamableHTTPTransport } from '@hono/mcp';
import { Hono } from 'hono';
import type { Services } from '../service/index.js';
import { createMcpServer, type McpOptions } from './server.js';

/** 无状态 Streamable HTTP：每个请求独立 server+transport，Services 共享。 */
export function mcpRoute(services: Services, opts: McpOptions = {}) {
  const route = new Hono();
  route.all('/', async c => {
    const transport = new StreamableHTTPTransport({ sessionIdGenerator: undefined });
    await createMcpServer(services, opts).connect(transport);
    return transport.handleRequest(c);
  });
  return route;
}
