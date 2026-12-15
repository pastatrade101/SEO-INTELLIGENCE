<?php

namespace App\Mailbox\Provider;

use App\Mailbox\Hosts;

/** Real IMAP, except the in-memory dev mailbox on *.fake-mail.test (local development only). */
final class RoutingProvider implements MailProvider
{
    public function __construct(private readonly ImapProvider $imap, private readonly FakeProvider $fake) {}

    public function connect(array $server, string $password): MailSession
    {
        return Hosts::isFake($server['host']) ? $this->fake->connect($server, $password) : $this->imap->connect($server, $password);
    }
}
