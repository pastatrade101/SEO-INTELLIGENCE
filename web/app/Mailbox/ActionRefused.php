<?php

namespace App\Mailbox;

use RuntimeException;

/** An action that cannot be done, with a code for the phone app and plain words for people. */
final class ActionRefused extends RuntimeException
{
    public function __construct(public readonly string $reason, string $message)
    {
        parent::__construct($message);
    }
}
