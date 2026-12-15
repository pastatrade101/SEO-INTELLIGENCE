<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/**
 * What brings a visitor to SEO Check, kept with each check, and a short log
 * of checks that outlives the 24-hour report (seo:prune keeps it 12 months).
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::table('scans', function (Blueprint $table) {
            $table->string('intent', 40)->nullable();
        });

        Schema::create('check_log', function (Blueprint $table) {
            $table->ulid('id')->primary();
            // The check while it is kept; no foreign key, the log outlives it.
            $table->string('scan_id', 26)->nullable()->index();
            $table->string('url', 2000);
            $table->string('host', 255)->index();
            $table->string('intent', 40)->nullable();
            $table->unsignedInteger('max_pages');
            $table->boolean('javascript')->default(false);
            $table->boolean('again')->default(false);
            $table->string('status', 20)->default('running');
            $table->string('verdict', 60)->nullable();
            $table->unsignedInteger('pages_checked')->nullable();
            $table->unsignedInteger('serious_issues')->nullable();
            $table->timestamp('finished_at')->nullable();
            $table->timestamps();
            $table->index('created_at');
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('check_log');
        Schema::table('scans', function (Blueprint $table) {
            $table->dropColumn('intent');
        });
    }
};
