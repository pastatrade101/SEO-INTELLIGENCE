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

    public function send(array $server, string $password, string $from, array $recipients, string $raw): string
    {
        return Hosts::isFake($server['host']) ? $this->fake->send($server, $password, $from, $recipients, $raw) : $this->imap->send($server, $password, $from, $recipients, $raw);
    }

    public function checkSending(array $server, string $password): void
    {
        Hosts::isFake($server['host']) ? $this->fake->checkSending($server, $password) : $this->imap->checkSending($server, $password);
    }

    public function watch(array $server, string $password, string $folder): MailWatch
    {
        return Hosts::isFake($server['host']) ? $this->fake->watch($server, $password, $folder) : $this->imap->watch($server, $password, $folder);
    }
}
