export type ErrorCode = 'VALIDATION' | 'NOT_FOUND' | 'PARENT_STATUS_DERIVED' | 'BACKUP_BUSY' | 'BACKUP_FAILED' | 'RESTORE_FAILED' | 'PAYLOAD_TOO_LARGE';

/** 业务错误：带稳定错误码与 HTTP 状态，由用户层翻译成响应。 */
export class AppError extends Error {
  constructor(public code: ErrorCode, message: string, public status: 400 | 404 | 409 | 413 | 502) { super(message); }
  static notFound(what: string) { return new AppError('NOT_FOUND', `${what} not found`, 404); }
  static validation(msg: string) { return new AppError('VALIDATION', msg, 400); }
}
