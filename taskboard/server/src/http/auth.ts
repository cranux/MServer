import type { MiddlewareHandler } from 'hono';
import { bearerAuth } from 'hono/bearer-auth';

/** Bearer 鉴权；额外接受 `?token=`（EventSource 无法带 header）。 */
export const auth = (token: string): MiddlewareHandler => async (c, next) => {
  if (c.req.query('token') === token) return next();
  return bearerAuth({ token })(c, next);
};
