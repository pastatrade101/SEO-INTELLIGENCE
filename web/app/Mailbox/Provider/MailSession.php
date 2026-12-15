<?php

namespace App\Mailbox\Provider;

use DateTimeInterface;

/**
 * One signed-in connection to a mailbox. Everything here speaks IMAP's
 * terms: folder paths, UIDs and flags. Methods throw App\Mailbox\MailError.
 */
interface MailSession
{
    /** @return list<array{path: string, name: string, delimiter: ?string, special_use: ?string, selectable: bool}> */
    public function folders(): array;

    /**
     * Opens a folder: read-only unless $write.
     *
     * @return array{uidvalidity: int, uidnext: int, exists: int}
     */
    public function open(string $path, bool $write = false): array;

    /** @return list<int> UIDs in the open folder, ascending; since null = all of them */
    public function search(?DateTimeInterface $since): array;

    /**
     * Whole messages without marking them read.
     *
     * @param  list<int>  $uids
     * @return array<int, array{raw: string, flags: list<string>}>
     */
    public function fetch(array $uids): array;

    /**
     * @param  list<int>  $uids  empty = every message in the open folder
     * @return array<int, list<string>>
     */
    public function flags(array $uids = []): array;

    /** @param  list<int>  $uids */
    public function store(array $uids, array $flags, bool $add): void;

    /** @param  list<int>  $uids */
    public function move(array $uids, string $targetPath): void;

    /** Deletes for good: marks \Deleted and expunges these UIDs. @param  list<int>  $uids */
    public function expunge(array $uids): void;

    /**
     * Puts a message into a folder (the copy in Sent).
     *
     * @param  list<string>  $flags
     */
    public function append(string $path, string $raw, array $flags): void;

    /**
     * UIDs in the open folder whose Message-ID is this one (without < >).
     *
     * @return list<int>
     */
    public function findMessageId(string $messageId): array;

    public function close(): void;
}
