<?php

namespace App\Console\Commands;

use Illuminate\Console\Command;
use Illuminate\Database\Connection;
use Illuminate\Support\Facades\DB;

/**
 * One-off move from the old SQLite file to the database the app uses now
 * (PostgreSQL on the self-hosted Supabase). Copies checks, quote requests,
 * admin users, settings and the daily counts, keeping their ids. Sessions,
 * cache and jobs are left behind. Refuses to copy into tables that already
 * have rows, so it cannot run twice. Prints counts only.
 */
class ImportSqlite extends Command
{
    protected $signature = 'seo:import-sqlite {path : The old SQLite file, e.g. /app/storage/database.sqlite}';

    protected $description = 'Copy checks, quote requests and users from the old SQLite database into this one';

    /** In foreign-key order: quote requests point at checks. */
    private const TABLES = ['users', 'scans', 'quote_requests', 'settings', 'daily_check_counts'];

    public function handle(): int
    {
        $path = (string) $this->argument('path');
        if (! is_file($path)) {
            $this->error("No SQLite file at $path.");

            return self::FAILURE;
        }
        $target = DB::connection();
        if ($target->getDriverName() === 'sqlite' && realpath($path) === realpath((string) $target->getDatabaseName())) {
            $this->error('That file is the database this app already uses.');

            return self::FAILURE;
        }
        config(['database.connections.old_sqlite' => [
            'driver' => 'sqlite',
            'database' => $path,
            'prefix' => '',
            'foreign_key_constraints' => false,
        ]]);
        $source = DB::connection('old_sqlite');

        $tables = array_values(array_filter(self::TABLES, fn (string $t) => $source->getSchemaBuilder()->hasTable($t)));
        foreach ($tables as $table) {
            if ($target->table($table)->exists()) {
                $this->error("The $table table here already has rows. Nothing was copied.");

                return self::FAILURE;
            }
        }

        $copied = $target->transaction(function () use ($source, $target, $tables) {
            $copied = [];
            foreach ($tables as $table) {
                $copied[$table] = $this->copy($source, $target, $table);
            }
            if ($target->getDriverName() === 'pgsql') {
                foreach (['users', 'quote_requests'] as $table) {
                    // Rows came with their ids: start new ids after them.
                    $target->statement(
                        "SELECT setval(pg_get_serial_sequence(?, 'id'), COALESCE((SELECT MAX(id) FROM \"$table\"), 0) + 1, false)",
                        [$table]
                    );
                }
            }

            return $copied;
        });
        DB::purge('old_sqlite');

        $this->info('Copied '.collect($copied)->map(fn (int $n, string $t) => "$n $t")->join(', ').'.');

        return self::SUCCESS;
    }

    /** Copies the columns both databases have, 500 rows at a time. */
    private function copy(Connection $source, Connection $target, string $table): int
    {
        $columns = array_values(array_intersect(
            $source->getSchemaBuilder()->getColumnListing($table),
            $target->getSchemaBuilder()->getColumnListing($table),
        ));
        $count = 0;
        $source->table($table)->select($columns)->orderBy($columns[0])->chunk(500, function ($rows) use ($target, $table, &$count) {
            $target->table($table)->insert($rows->map(fn ($row) => (array) $row)->all());
            $count += $rows->count();
        });

        return $count;
    }
}
