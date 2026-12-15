<?php

namespace App\Mailbox\Provider;

use App\Mailbox\MailError;

/** Opens sessions to mail servers. ImapProvider for real servers; FakeProvider in tests and local demos. */
interface MailProvider
{
    /**
     * @param  array{host: string, port: int, security: string, username: string}  $server
     *
     * @throws MailError
     */
    public function connect(array $server, string $password): MailSession;
}
