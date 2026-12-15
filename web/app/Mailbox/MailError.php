<?php

namespace App\Mailbox;

use RuntimeException;

/**
 * Something went wrong talking to a mail server, in plain words for the
 * person (never a password, a server banner or a stack trace).
 *
 * kind: auth (username or password refused), host (the name is not
 * allowed), connect (cannot reach it), tls (certificate or encryption
 * problem), server (the server refused an action), read (an answer this
 * app could not read), unsupported (the server cannot do this, e.g. no IMAP
 * IDLE).
 */
final class MailError extends RuntimeException
{
    public function __construct(public readonly string $kind, string $message)
    {
        parent::__construct($message);
    }

    public function isAuth(): bool
    {
        return $this->kind === 'auth';
    }
}
