export class MetricsClient<TEvents extends Record<string, unknown>> {
  metric<E extends keyof TEvents>(
    _event: E,
    _payload: TEvents[E],
    _metadata?: unknown,
  ) {}

  async flush() {}

  setEndpoint(_endpoint: string) {}
}
