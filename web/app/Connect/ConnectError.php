<?php

namespace App\Connect;

use RuntimeException;

/** A Makutano Connect call that did not work, with the status and code the phone app is told. */
final class ConnectError extends RuntimeException
{
    public function __construct(public readonly int $status, public readonly string $reason, string $message)
    {
        parent::__construct($message);
    }
}
