<?php

namespace App\Mailbox;

use RuntimeException;

/**
 * Sending did not work, in plain words. temporary: the server said "try
 * later" (or could not be reached) before taking the message, so it is safe to
 * try again by itself. maybeSent: the connection broke after the whole message
 * was handed over, so it may or may not have gone; it is never sent again
 * without the person's yes. Otherwise it was refused and did not go.
 */
final class SendError extends RuntimeException
{
    public function __construct(string $message, public readonly bool $temporary = false, public readonly bool $maybeSent = false)
    {
        parent::__construct($message);
    }
}
