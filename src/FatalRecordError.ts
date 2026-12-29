/** Stop a stream when skipping this record would violate its operation's contract. */
export class FatalRecordError extends Error {}
