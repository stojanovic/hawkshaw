# Using Dev VM for development

## Bootstrap - outside the container

First, you need to bootstrap the Docker container by running the following command:

```
cd devtools
make docker-image
```

## Start dev env  - outside the container

Then, you can connect to your Docker container using the following command:

```
cd devtools
make shell
```

Make sure you install the dependencies by running the `pnpm install` command in the root folder of the project.

To start Claude Code, simply type `claude` (CLI will prompt you to login). **IMPORTANT NOTE:** CLI will not be able to open the browser directly, you need to copy the URL and then paste the code from the Claude login page.

## Attach to a session  - outside the container

If you want another session in the same container (e.g., to run the web app), run the following command:

```
cd devtools
make attach
```

You can start the web app using `pnpm --filter @competitortracker/web dev` (or `pnpm dev` to run every dev server at once). You might need to append `--host` to allow connecting from the host by running `pnpm --filter @competitortracker/web dev -- --host`.
