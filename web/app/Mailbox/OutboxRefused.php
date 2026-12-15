<?php

namespace App\Mailbox;

use RuntimeException;

/** A send, draft or upload that cannot be done as asked, with the code the phone app reads. */
final class OutboxRefused extends RuntimeException
{
    public function __construct(public readonly int $status, public readonly string $reason, string $message, public readonly ?string $field = null)
    {
        parent::__construct($message);
    }
}
