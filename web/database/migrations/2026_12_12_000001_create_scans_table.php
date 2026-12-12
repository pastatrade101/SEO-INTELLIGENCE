<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        // One row per check started from this app. The crawl and all its
        // results live in the SEO engine; this keeps the list of checks.
        Schema::create('scans', function (Blueprint $table) {
            $table->ulid('id')->primary();
            $table->string('url');
            $table->string('host');
            $table->unsignedInteger('max_pages');
            $table->uuid('website_id');
            $table->uuid('crawl_id')->index();
            // running, done, failed or cancelled
            $table->string('status')->default('running');
            $table->string('verdict')->nullable();
            $table->unsignedInteger('pages_checked')->nullable();
            $table->unsignedInteger('serious_issues')->nullable();
            $table->text('error')->nullable();
            $table->timestamp('finished_at')->nullable();
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('scans');
    }
};
